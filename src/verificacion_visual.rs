//! Verificación visual (v0.35, fidelidad antes que velocidad):
//! después de escribir el .docx, el motor lo compara VISUALMENTE con
//! el PDF original, página por página — palabras, colores dominantes e
//! imágenes — y saca la similitud visual por página en el reporte. La
//! métrica principal pasa a ser esta similitud por página, además del
//! conteo global de palabras (verificacion.rs). El bucle queda como
//! chequeo permanente después de cada versión, no como un script de
//! una sola vez.
//!
//! El .docx se relee de su document.xml y se parte en segmentos por
//! página en los saltos que el propio escritor emite (pageBreakBefore
//! en el primer párrafo de cada página, o el párrafo con
//! `<w:br w:type="page"/>` cuando una tabla se interpone). Cada
//! segmento aporta: palabras (w:t por párrafo, como contar_xml),
//! colores (w:shd, w:color y a:srgbClr, en mayúsculas) e imágenes
//! (un wp:extent por dibujo). Del PDF se toman, por página: palabras
//! (mismo conteo que la verificación global), colores dominantes
//! (rellenos y dibujos con área ≥5% de la página, sin el blanco) e
//! imágenes colocadas.
//!
//! Puntuación por página: 50% palabras (mín/máx), 30% colores
//! (dominantes del PDF presentes en el segmento), 20% imágenes
//! (mín/máx). Una página vacía en ambos lados puntúa 100. El reporte
//! recoge la media y las peores páginas (<85) con su desglose. Los
//! folios (campos PAGE, no texto) y los marcadores de lista (los
//! numera Word) no cuentan como palabras faltantes: la verificación
//! global ya los descuenta y aquí el conteo por página los trata
//! igual que ella (los pies se saltan al contar el PDF).

use crate::config::Config;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::{HashMap, HashSet};
use std::io::Cursor;

/// Similitud visual de una página del PDF contra su segmento del .docx.
#[derive(Debug, Clone, Default)]
pub struct PaginaVisual {
    /// Número de página del PDF (1-based).
    pub pagina: u32,
    /// Palabras en el PDF / en el segmento del .docx.
    pub palabras_pdf: usize,
    pub palabras_docx: usize,
    /// Colores dominantes del PDF (hex RRGGBB) que NO aparecen en el
    /// segmento del .docx.
    pub colores_faltan: Vec<String>,
    /// Colores dominantes del PDF en la página.
    pub colores_pdf: usize,
    /// Imágenes colocadas en el PDF / dibujos en el segmento.
    pub imagenes_pdf: usize,
    pub imagenes_docx: usize,
    /// Puntuación 0..100 (50% palabras, 30% colores, 20% imágenes).
    pub puntuacion: f32,
    /// Página perdida según el denominador independiente
    /// (v0.91, R140): declarada en el original y sin contenido
    /// legible; puntúa 0 aunque salga vacía en ambos lados.
    pub perdida_independiente: bool,
}

/// Resultado de la verificación visual de todo el documento.
#[derive(Debug, Default)]
pub struct VerificacionVisual {
    /// Una entrada por página del PDF (en orden).
    pub paginas: Vec<PaginaVisual>,
    /// Media de las puntuaciones por página (0..100).
    pub media: f32,
    /// Peores páginas (puntuación < 85), de peor a menos mala.
    pub peor: Vec<PaginaVisual>,
    /// (v0.84, R123) Segmentos del .docx y si la media es global:
    /// en modo fiel sin saltos el .docx trae 1–2 segmentos para
    /// 32 páginas y puntuar por página medía la ausencia de
    /// saltos, no el parecido (25,4% artefacto). Con segmentos
    /// insuficientes la media es la global del documento
    /// (palabras/colores/imágenes totales) y no hay peores.
    pub segmentos: usize,
    pub global: bool,
}

/// Segmento del .docx correspondiente a una página del PDF.
#[derive(Debug, Default)]
struct SegmentoDocx {
    palabras: usize,
    colores: HashSet<String>,
    /// Áreas de las imágenes (pic:pic) del segmento, en pt². Se
    /// guarda el área (no solo el conteo) porque la verificación
    /// excluye las imágenes de fondo (≥80% de la página): su área
    /// se compara con la de la página del PDF.
    imagenes_areas: Vec<f32>,
}

/// Parte document.xml en segmentos por página, en los saltos que el
/// propio escritor emite: un párrafo con pageBreakBefore ABRE la
/// página siguiente (ese párrafo ya pertenece a la nueva página); un
/// párrafo con `<w:br w:type="page"/>` o con un sectPr de cambio de
/// sección (w:type nextPage, o sin w:type — el continuo NO salta de
/// página) CIERRA la página actual (el párrafo es el salto en sí y
/// pertenece a la página que termina). El primer segmento es la
/// página 1. Si el .docx trae menos segmentos que páginas el PDF,
/// las páginas sin segmento puntúan 0 en palabras e imágenes
/// (contenido perdido); si trae más, los sobrantes se ignoran.
fn segmentar_document_xml(xml: &str) -> Vec<SegmentoDocx> {
    let mut segmentos: Vec<SegmentoDocx> = vec![SegmentoDocx::default()];
    let mut lector = Reader::from_str(xml);
    lector.config_mut().trim_text(false);
    let mut en_t = false;
    let mut en_p = false;
    let mut texto_parrafo = String::new();
    let mut abre_pagina = false;
    let mut cierra_pagina = false;
    // Cambio de sección dentro del párrafo actual: sectPr con tipo
    // nextPage (o sin tipo) cierra la página; el continuo no.
    // `en_sectpr` dice si el lector está dentro del sectPr (para
    // leer su w:type); `tuvo_sectpr` recuerda que el párrafo trajo
    // uno, porque al cerrar el párrafo el sectPr ya terminó.
    let mut en_sectpr = false;
    let mut tuvo_sectpr = false;
    let mut sectpr_tipo: Option<String> = None;
    // Colores e imágenes se acumulan por párrafo y se vuelcan al
    // segmento al cerrar el párrafo, para que un salto de página y su
    // contenido caigan en el segmento correcto. `profundidad_p`
    // cuenta los <w:p> anidados (un cuadro de texto trae su propio
    // <w:p> dentro del párrafo que lo contiene): solo el párrafo
    // exterior reinicia y vuelca, para no perder las imágenes ni el
    // texto del párrafo que envuelve el cuadro.
    let mut colores_parrafo: HashSet<String> = HashSet::new();
    let mut imagenes_parrafo: Vec<f32> = Vec::new();
    let mut profundidad_p = 0usize;
    // Área del último wp:extent visto dentro del dibujo actual, en
    // pt² (1 pt = 12700 EMU). El extent llega antes que el pic:pic
    // del mismo dibujo; se atribuye al pic cuando este aparece. Se
    // borra al abrir un dibujo nuevo (wp:inline/wp:anchor), para no
    // atribuir a un pic el extent de una forma.
    let mut ultima_extent_pt2: Option<f32> = None;
    let volcar_parrafo = |segmentos: &mut Vec<SegmentoDocx>,
                              texto: &mut String,
                              colores: &mut HashSet<String>,
                              imagenes: &mut Vec<f32>,
                              abre_pagina: &mut bool,
                              cierra_pagina: &mut bool| {
        if *abre_pagina {
            segmentos.push(SegmentoDocx::default());
            *abre_pagina = false;
        }
        let seg = segmentos.last_mut().expect("siempre hay un segmento");
        seg.palabras += texto.split_whitespace().count();
        texto.clear();
        for c in colores.drain() {
            seg.colores.insert(c);
        }
        seg.imagenes_areas.append(imagenes);
        if *cierra_pagina {
            segmentos.push(SegmentoDocx::default());
            *cierra_pagina = false;
        }
    };
    loop {
        match lector.read_event() {
            // Elementos con hijos: párrafos, texto, secciones e
            // imágenes. Un <w:p/> VACÍO llega como Empty, no como
            // Start: no toca la profundidad (si no, la profundidad
            // quedaba atascada en 1 para siempre y los saltos dejaban
            // de segmentar).
            Ok(Event::Start(e)) => {
                match e.name().as_ref() {
                    b"w:p" => {
                        if profundidad_p == 0 {
                            en_p = true;
                            texto_parrafo.clear();
                            colores_parrafo.clear();
                            imagenes_parrafo.clear();
                            abre_pagina = false;
                            cierra_pagina = false;
                            en_sectpr = false;
                            tuvo_sectpr = false;
                            sectpr_tipo = None;
                        }
                        profundidad_p += 1;
                    }
                    b"w:t" => {
                        en_t = true;
                    }
                    b"w:sectPr" => {
                        en_sectpr = true;
                        tuvo_sectpr = true;
                    }
                    b"pic:pic" => {
                        // Una imagen real (foto, dibujo rasterizado,
                        // fondo 1×1): su graphicData es
                        // ".../drawingml/2006/picture" y trae pic:pic.
                        // NO contar wp:extent: las formas nativas
                        // (bandas, reglas, rectángulos) también lo
                        // traen y no son imágenes del PDF. Se guarda
                        // el área del extent del dibujo (0.0 si no se
                        // vio): la verificación excluye los fondos
                        // (≥80% de la página).
                        imagenes_parrafo.push(ultima_extent_pt2.take().unwrap_or(0.0));
                    }
                    b"wp:inline" | b"wp:anchor" => {
                        // Nuevo dibujo: el extent anterior (si lo
                        // hubo) era de otro dibujo.
                        ultima_extent_pt2 = None;
                    }
                    _ => {}
                }
            }
            // Elementos vacíos (autocerrados): saltos, tipos y
            // colores. Se leen también aquí por si alguno llegara
            // como Start en otro XML.
            Ok(Event::Empty(e)) => {
                match e.name().as_ref() {
                    b"wp:extent" => {
                        // Tamaño del dibujo actual, en EMU → pt².
                        let mut cx: Option<f64> = None;
                        let mut cy: Option<f64> = None;
                        for a in e.attributes().flatten() {
                            if a.key.as_ref() == b"cx" {
                                cx = std::str::from_utf8(a.value.as_ref())
                                    .ok()
                                    .and_then(|v| v.parse::<f64>().ok());
                            } else if a.key.as_ref() == b"cy" {
                                cy = std::str::from_utf8(a.value.as_ref())
                                    .ok()
                                    .and_then(|v| v.parse::<f64>().ok());
                            }
                        }
                        if let (Some(cx), Some(cy)) = (cx, cy) {
                            ultima_extent_pt2 =
                                Some(((cx / 12700.0) * (cy / 12700.0)) as f32);
                        }
                    }
                    b"w:pageBreakBefore" => {
                        abre_pagina = true;
                    }
                    b"w:type" if en_sectpr => {
                        for a in e.attributes().flatten() {
                            if a.key.as_ref() == b"w:val" {
                                if let Ok(v) = std::str::from_utf8(a.value.as_ref()) {
                                    sectpr_tipo = Some(v.to_string());
                                }
                            }
                        }
                    }
                    b"w:br" => {
                        // <w:br w:type="page"/>: salto explícito.
                        let mut es_pagina = false;
                        for a in e.attributes().flatten() {
                            if a.key.as_ref() == b"w:type"
                                && a.value.as_ref() == b"page"
                            {
                                es_pagina = true;
                            }
                        }
                        if es_pagina {
                            cierra_pagina = true;
                        }
                    }
                    b"w:shd" | b"w:color" | b"a:srgbClr" => {
                        for a in e.attributes().flatten() {
                            let clave = a.key.as_ref();
                            if (e.name().as_ref() == b"w:shd" && clave == b"w:fill")
                                || (e.name().as_ref() == b"w:color" && clave == b"w:val")
                                || (e.name().as_ref() == b"a:srgbClr" && clave == b"val")
                            {
                                if let Ok(v) = std::str::from_utf8(a.value.as_ref()) {
                                    let hex = v.trim().to_ascii_uppercase();
                                    if hex.len() == 6
                                        && hex.chars().all(|c| c.is_ascii_hexdigit())
                                    {
                                        colores_parrafo.insert(hex);
                                    }
                                }
                            }
                        }
                    }
                    // <w:p/> vacío: no es un párrafo con contenido;
                    // se ignora (ni profundidad ni volcado).
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                if en_t && en_p {
                    if let Ok(t) = e.unescape() {
                        texto_parrafo.push_str(&t);
                    }
                }
            }
            Ok(Event::End(e)) => match e.name().as_ref() {
                b"w:t" => {
                    en_t = false;
                }
                b"w:sectPr" => {
                    en_sectpr = false;
                }
                b"w:p" => {
                    if profundidad_p > 0 {
                        profundidad_p -= 1;
                    }
                    if profundidad_p == 0 {
                        en_p = false;
                        // Cambio de sección no continuo: la página
                        // termina en este párrafo (el siguiente abre otra).
                        if tuvo_sectpr && sectpr_tipo.as_deref() != Some("continuous") {
                            cierra_pagina = true;
                        }
                        volcar_parrafo(
                            &mut segmentos,
                            &mut texto_parrafo,
                            &mut colores_parrafo,
                            &mut imagenes_parrafo,
                            &mut abre_pagina,
                            &mut cierra_pagina,
                        );
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            _ => {}
        }
    }
    // El último párrafo puede no cerrarse en XML recortado; se vuelca
    // lo acumulado si queda texto.
    if en_p && !texto_parrafo.trim().is_empty() {
        volcar_parrafo(
            &mut segmentos,
            &mut texto_parrafo,
            &mut colores_parrafo,
            &mut imagenes_parrafo,
            &mut abre_pagina,
            &mut cierra_pagina,
        );
    }
    // Un segmento final vacío (por un salto al final del documento)
    // no es una página: se quita.
    while segmentos.len() > 1 {
        let ultimo = segmentos.last().expect("al menos un segmento");
        if ultimo.palabras == 0 && ultimo.colores.is_empty() && ultimo.imagenes_areas.is_empty() {
            segmentos.pop();
        } else {
            break;
        }
    }
    segmentos
}

/// Área visible de una página del PDF, en pt²: el área de su CropBox
/// cuando lo trae (el rectángulo que realmente se ve), y el área del
/// MediaBox cuando no (sin CropBox, o CropBox igual al MediaBox).
/// Cero cambio de comportamiento sin CropBox: en ese caso devuelve
/// exactamente `ancho_pt * alto_pt`.
fn area_visible(p: &crate::pdf_entrada::PaginaExtraida) -> f32 {
    match p.cropbox {
        Some((x0, y0, x1, y1)) => ((x1 - x0).abs() * (y1 - y0).abs()).max(1.0),
        None => (p.ancho_pt * p.alto_pt).max(1.0),
    }
}

/// Pre-pase (v0.42, punto 5): imágenes repetidas iguales. Por cada
/// objeto de imagen, en qué páginas aparece y con qué rectángulo.
/// Una imagen repetida igual (mismo objeto, mismo rectángulo ±2 pt)
/// en 2+ páginas es un fondo común (membrete o logo de encabezado).
/// Es la MISMA regla que el pre-pase de `reconstruccion.rs`: el
/// verificador tiene que decidir «fondo» exactamente como el
/// escritor, o una foto que el escritor dejó en línea se cuenta como
/// ausente (o al revés). `paginas` es la lista expandida, en orden;
/// las mitades de una página partida comparten `numero` y no cuentan
/// como repetición (es la misma página original).
fn imagenes_repetidas(
    paginas: impl IntoIterator<Item = (u32, f32, f32, f32, f32, lopdf::ObjectId)>,
) -> HashMap<lopdf::ObjectId, bool> {
    let mut apariciones: HashMap<lopdf::ObjectId, Vec<(u32, f32, f32, f32, f32)>> =
        HashMap::new();
    for (numero, x, y, ancho, alto, id) in paginas {
        apariciones
            .entry(id)
            .or_default()
            .push((numero, x, y, ancho, alto));
    }
    let mut repetida_igual: HashMap<lopdf::ObjectId, bool> = HashMap::new();
    for (id, lista) in &apariciones {
        let mut repetida = false;
        for i in 0..lista.len() {
            for j in i + 1..lista.len() {
                let (p0, x0, y0, a0, h0) = lista[i];
                let (p1, x1, y1, a1, h1) = lista[j];
                if p0 != p1
                    && (x0 - x1).abs() <= 2.0
                    && (y0 - y1).abs() <= 2.0
                    && (a0 - a1).abs() <= 2.0
                    && (h0 - h1).abs() <= 2.0
                {
                    repetida = true;
                }
            }
        }
        repetida_igual.insert(*id, repetida);
    }
    repetida_igual
}

/// Imágenes que cuentan en la puntuación por página, lado PDF: las
/// colocadas (XObject) que el escritor pone EN LÍNEA más los dibujos
/// de vectores que la reconstrucción rasteriza a PNG (forma nativa =
/// None): en el .docx ambos son pic:pic del cuerpo.
///
/// El «fondo» NO se decide aquí por área (ese fue el error de la
/// v0.41): se decide con EXACTAMENTE la clasificación del escritor
/// (`clasificar_imagen`, mismo umbral del 80% lineal en ancho Y alto
/// contra el tamaño efectivo de la página, misma condición de texto
/// encima, misma repetición). La foto a sangre del Cosmos (622×622
/// sobre una página de 612×792, sin texto encima) es contenido en
/// línea para el escritor — cubre el CropBox pero no el 80% del alto
/// efectivo — y el verificador tiene que contarla como tal: con el
/// filtro por área (≥80% del CropBox) se excluía en el lado PDF
/// mientras el Word la traía como foto del cuerpo (reescalada al
/// ancho útil, ~69% del área visible), y la página puntuaba 80,0%
/// con «imágenes 1/0» aunque no faltara nada. Los dibujos
/// rasterizados siempre van al cuerpo (el escritor no los manda
/// nunca al encabezado), así que siempre cuentan.
fn imagenes_pdf_cuentan(
    imagenes: &[crate::pdf_entrada::ImagenExtraida],
    dibujos: &[crate::pdf_entrada::DibujoVectorial],
    fragmentos: &[crate::pdf_entrada::Fragmento],
    ancho_pagina: f32,
    alto_pagina: f32,
    repetida_igual: &HashMap<lopdf::ObjectId, bool>,
) -> usize {
    imagenes
        .iter()
        .filter(|img| {
            let repetida = repetida_igual.get(&img.id_objeto).copied().unwrap_or(false);
            crate::reconstruccion_figuras::clasificar_imagen(
                img,
                fragmentos,
                ancho_pagina,
                alto_pagina,
                repetida,
            ) != crate::reconstruccion_figuras::ClaseImagen::Fondo
        })
        .count()
        + dibujos.iter().filter(|d| d.forma.is_none()).count()
}

/// Imágenes que cuentan en la puntuación por página, lado Word:
/// TODAS las del segmento. Cada pic del cuerpo es contenido por
/// construcción: el escritor manda los fondos al encabezado
/// (headerN.xml), que el segmentador no lee. No hay filtro por área
/// en este lado: un filtro así excluiría la foto a sangre
/// reescalada al ancho útil, que es contenido y el lado PDF la
/// cuenta (ver `imagenes_pdf_cuentan`). La simetría no está en
/// aplicar el mismo número a los dos lados, sino en aplicar en los
/// dos lados la MISMA decisión del escritor («fondo» = al
/// encabezado, «en línea» = al cuerpo).
fn imagenes_docx_cuentan(areas: &[f32]) -> usize {
    areas.len()
}

/// Colores dominantes de una página del PDF: rellenos sólidos y
/// dibujos con relleno cuya área es ≥5% de la página, sin el blanco
/// (el fondo del papel no es un color del diseño). En hex RRGGBB,
/// sin repetir, en orden de aparición. Un rectángulo tapado ENTERO
/// por una imagen de la página no cuenta: su color no se ve (la
/// columna lateral azul de la pág. 209 del Cosmos queda detrás de su
/// foto a página completa; el Word no la trae y no es una pérdida).
fn colores_dominantes_pagina(p: &crate::pdf_entrada::PaginaExtraida) -> Vec<String> {
    let area_pagina = area_visible(p);
    let mut vistos: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    let tapado_por_imagen = |x0: f32, y0: f32, x1: f32, y1: f32| {
        p.imagenes.iter().any(|img| {
            img.x <= x0 + 2.0
                && img.y <= y0 + 2.0
                && img.x + img.ancho_pt >= x1 - 2.0
                && img.y + img.alto_pt >= y1 - 2.0
        })
    };
    let anadir = |hex: String, area: f32, vistos: &mut HashSet<String>, out: &mut Vec<String>| {
        if hex != "FFFFFF" && area >= 0.05 * area_pagina && vistos.insert(hex.clone()) {
            out.push(hex);
        }
    };
    for r in &p.rellenos {
        let area = ((r.x1 - r.x0).abs() * (r.y1 - r.y0).abs()).max(0.0);
        if tapado_por_imagen(r.x0, r.y0, r.x1, r.y1) {
            continue;
        }
        anadir(r.hex(), area, &mut vistos, &mut out);
    }
    for d in &p.dibujos {
        if let Some((rr, gg, bb)) = d.color_relleno {
            let area = (d.ancho_pt.abs() * d.alto_pt.abs()).max(0.0);
            if tapado_por_imagen(d.x, d.y, d.x + d.ancho_pt, d.y + d.alto_pt) {
                continue;
            }
            anadir(
                format!("{:02X}{:02X}{:02X}", rr, gg, bb),
                area,
                &mut vistos,
                &mut out,
            );
        }
    }
    out
}

/// Puntuación de una página: 50% palabras, 30% colores, 20%
/// imágenes. Cada componente es mín/máx (1.0 si ambos lados son 0,
/// salvo colores: 1.0 si el PDF no trae dominantes).
fn puntuar_pagina(
    palabras_pdf: usize,
    palabras_docx: usize,
    colores_pdf: &[String],
    colores_docx: &HashSet<String>,
    imagenes_pdf: usize,
    imagenes_docx: usize,
) -> (f32, Vec<String>) {
    let razon = |a: usize, b: usize| -> f32 {
        if a == 0 && b == 0 {
            1.0
        } else {
            (a.min(b) as f32) / (a.max(b) as f32)
        }
    };
    let p_palabras = razon(palabras_pdf, palabras_docx);
    let faltan: Vec<String> = colores_pdf
        .iter()
        .filter(|c| !colores_docx.contains(c.as_str()))
        .cloned()
        .collect();
    let p_colores = if colores_pdf.is_empty() {
        1.0
    } else {
        1.0 - (faltan.len() as f32) / (colores_pdf.len() as f32)
    };
    let p_imagenes = razon(imagenes_pdf, imagenes_docx);
    let total = 0.5 * p_palabras + 0.3 * p_colores + 0.2 * p_imagenes;
    (total * 100.0, faltan)
}

/// Compara visualmente el .docx escrito (bytes) con el PDF original,
/// página por página. `paginas` es la lista EXPANDIDA (pliegos e
/// imposiciones partidos, `reconstruccion::paginas_expandidas`): el
/// .docx tiene un segmento por cada página expandida, en el mismo
/// orden. Las mitades de una página partida conservan el mismo
/// `numero`, así que se fusionan en una sola entrada (palabras e
/// imágenes sumadas, colores unidos) antes de puntuar. No toca disco:
/// lee document.xml del ZIP en memoria.
pub fn verificar_visual(
    paginas: &[crate::pdf_entrada::PaginaExtraida],
    docx: &[u8],
    config: &Config,
) -> VerificacionVisual {
    let mut segmentos: Vec<SegmentoDocx> = Vec::new();
    if let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(docx)) {
        if let Ok(mut entrada) = zip.by_name("word/document.xml") {
            let mut texto = String::new();
            if std::io::Read::read_to_string(&mut entrada, &mut texto).is_ok() {
                segmentos = segmentar_document_xml(&texto);
            }
        }
    }
    // Datos crudos por página expandida, en orden.
    struct Crudo {
        numero: u32,
        palabras_pdf: usize,
        palabras_docx: usize,
        colores_pdf: HashSet<String>,
        colores_docx: HashSet<String>,
        imagenes_pdf: usize,
        imagenes_docx: usize,
    }
    let mut crudos: Vec<Crudo> = Vec::with_capacity(paginas.len());
    // Pre-pase: imágenes repetidas iguales (misma regla que el
    // escritor; ver `imagenes_repetidas`).
    let repetida_igual = imagenes_repetidas(paginas.iter().flat_map(|p| {
        p.imagenes.iter().map(move |img| {
            (
                p.numero,
                img.x,
                img.y,
                img.ancho_pt,
                img.alto_pt,
                img.id_objeto,
            )
        })
    }));
    for (i, p) in paginas.iter().enumerate() {
        let seg = segmentos.get(i);
        let palabras_docx = seg.map_or(0, |s| s.palabras);
        // Imágenes del segmento: TODAS cuentan (ver
        // `imagenes_docx_cuentan`): cada pic del cuerpo es contenido;
        // los fondos viven en el encabezado y el segmentador no los
        // lee. Sin filtro por área: la foto a sangre reescalada al
        // ancho útil es contenido y el lado PDF la cuenta.
        let imagenes_docx = seg.map_or(0, |s| imagenes_docx_cuentan(&s.imagenes_areas));
        let colores_docx: HashSet<String> = seg.map(|s| s.colores.clone()).unwrap_or_default();
        crudos.push(Crudo {
            numero: p.numero,
            palabras_pdf: crate::verificacion::palabras_pagina(p, config),
            palabras_docx,
            colores_pdf: colores_dominantes_pagina(p).into_iter().collect(),
            colores_docx,
            // Imágenes del PDF en la página: las colocadas (XObject)
            // que el escritor pone en línea más los dibujos de
            // vectores que la reconstrucción rasteriza a PNG (forma
            // nativa = None): en el .docx ambos son pic:pic del
            // cuerpo. (Los racimos densos ya vienen agrupados en la
            // lista de dibujos: cada racimo es un solo dibujo con
            // forma None, así que no se suma nada más; los casi
            // vacíos que la reconstrucción descarta son raros y no se
            // descuentan: el conteo puede pasarse en una unidad en
            // esas páginas.) El «fondo» es el del escritor (ver
            // `imagenes_pdf_cuentan`): una imagen que el escritor
            // manda al encabezado (el "Membrete" del simposio, el
            // logo repetido) no se cuenta aquí — su presencia la
            // verifica el conteo global de medios (verificacion.rs),
            // no la puntuación por página.
            imagenes_pdf: imagenes_pdf_cuentan(
                &p.imagenes,
                &p.dibujos,
                &p.fragmentos,
                p.ancho_efectivo(),
                p.alto_efectivo(),
                &repetida_igual,
            ),
            imagenes_docx,
        });
    }
    // Fusiona las mitades de una página partida (mismo `numero`
    // seguidas): una sola entrada por página original del PDF.
    let mut resultado = VerificacionVisual::default();
    let mut i = 0;
    while i < crudos.len() {
        let mut j = i;
        let mut palabras_pdf = 0usize;
        let mut palabras_docx = 0usize;
        let mut colores_pdf: HashSet<String> = HashSet::new();
        let mut colores_docx: HashSet<String> = HashSet::new();
        let mut imagenes_pdf = 0usize;
        let mut imagenes_docx = 0usize;
        while j < crudos.len() && crudos[j].numero == crudos[i].numero {
            palabras_pdf += crudos[j].palabras_pdf;
            palabras_docx += crudos[j].palabras_docx;
            colores_pdf.extend(crudos[j].colores_pdf.iter().cloned());
            colores_docx.extend(crudos[j].colores_docx.iter().cloned());
            imagenes_pdf += crudos[j].imagenes_pdf;
            imagenes_docx += crudos[j].imagenes_docx;
            j += 1;
        }
        let colores_pdf_vec: Vec<String> = colores_pdf.into_iter().collect();
        let (puntuacion, faltan) = puntuar_pagina(
            palabras_pdf,
            palabras_docx,
            &colores_pdf_vec,
            &colores_docx,
            imagenes_pdf,
            imagenes_docx,
        );
        resultado.paginas.push(PaginaVisual {
            pagina: crudos[i].numero,
            palabras_pdf,
            palabras_docx,
            colores_faltan: faltan,
            colores_pdf: colores_pdf_vec.len(),
            imagenes_pdf,
            imagenes_docx,
            puntuacion,
            perdida_independiente: false,
        });
        i = j;
    }
    resultado.segmentos = segmentos.len();
    if segmentos.len() < paginas.len() && paginas.len() > 1 {
        // (v0.84, R123) Sin un segmento por página no hay
        // puntuación por página que valga: media global.
        resultado.global = true;
        let palabras_pdf: usize = resultado.paginas.iter().map(|p| p.palabras_pdf).sum();
        let palabras_docx: usize = segmentos.iter().map(|s| s.palabras).sum();
        let colores_pdf: HashSet<String> = crudos
            .iter()
            .flat_map(|c| c.colores_pdf.iter().cloned())
            .collect();
        let colores_docx: HashSet<String> = segmentos
            .iter()
            .flat_map(|s| s.colores.iter().cloned())
            .collect();
        let imagenes_pdf: usize = resultado.paginas.iter().map(|p| p.imagenes_pdf).sum();
        let imagenes_docx: usize = segmentos
            .iter()
            .map(|s| imagenes_docx_cuentan(&s.imagenes_areas))
            .sum();
        let colores_pdf_vec: Vec<String> = colores_pdf.into_iter().collect();
        let (media, _) = puntuar_pagina(
            palabras_pdf,
            palabras_docx,
            &colores_pdf_vec,
            &colores_docx,
            imagenes_pdf,
            imagenes_docx,
        );
        resultado.media = media;
        resultado.peor = Vec::new();
        return resultado;
    }
    if !resultado.paginas.is_empty() {
        resultado.media = resultado.paginas.iter().map(|p| p.puntuacion).sum::<f32>()
            / resultado.paginas.len() as f32;
    }
    let mut peor: Vec<PaginaVisual> = resultado
        .paginas
        .iter()
        .filter(|p| p.puntuacion < 85.0)
        .cloned()
        .collect();
    peor.sort_by(|a, b| {
        a.puntuacion
            .partial_cmp(&b.puntuacion)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    resultado.peor = peor;
    resultado
}

#[cfg(test)]
mod pruebas_verificacion_visual {
    use super::*;

    fn segmento(xml: &str) -> Vec<SegmentoDocx> {
        segmentar_document_xml(xml)
    }

    #[test]
    fn segmentar_un_solo_segmento_sin_saltos() {
        let xml = r#"<w:document><w:body><w:p><w:r><w:t>Hola mundo</w:t></w:r></w:p><w:p><w:r><w:t>Adiós</w:t></w:r></w:p></w:body></w:document>"#;
        let segs = segmento(xml);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].palabras, 3);
    }

    #[test]
    fn segmentar_page_break_before_abre_pagina() {
        let xml = r#"<w:document><w:body><w:p><w:r><w:t>Uno dos</w:t></w:r></w:p><w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>Tres</w:t></w:r></w:p></w:body></w:document>"#;
        let segs = segmento(xml);
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].palabras, 2);
        assert_eq!(segs[1].palabras, 1);
    }

    #[test]
    fn segmentar_br_page_cierra_pagina() {
        let xml = r#"<w:document><w:body><w:p><w:r><w:t>Uno</w:t></w:r></w:p><w:p><w:r><w:br w:type="page"/></w:r></w:p><w:p><w:r><w:t>Dos tres</w:t></w:r></w:p></w:body></w:document>"#;
        let segs = segmento(xml);
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].palabras, 1);
        assert_eq!(segs[1].palabras, 2);
    }

    #[test]
    fn segmentar_parrafo_vacio_no_atasca_la_profundidad() {
        // Un <w:p/> vacío (Empty, sin End) no debe dejar la
        // profundidad en 1 para siempre: los saltos siguientes
        // tienen que seguir segmentando.
        let xml = r#"<w:document><w:body><w:p><w:r><w:t>Uno</w:t></w:r></w:p><w:p/><w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>Dos</w:t></w:r></w:p></w:body></w:document>"#;
        let segs = segmento(xml);
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].palabras, 1);
        assert_eq!(segs[1].palabras, 1);
    }

    #[test]
    fn segmentar_sectpr_nextpage_cierra_pagina_y_continuo_no() {
        // Dos secciones nextPage: 3 segmentos. El sectPr continuo
        // (cambio a 2 columnas) no abre segmento nuevo. El párrafo
        // que trae el sectPr pertenece a la sección que CIERRA, no
        // a la que abre: [Uno, Dos] y [Tres].
        let xml = r#"<w:document><w:body><w:p><w:r><w:t>Uno</w:t></w:r></w:p><w:p><w:pPr><w:sectPr><w:type w:val="nextPage"/></w:sectPr></w:pPr><w:r><w:t>Dos</w:t></w:r></w:p><w:p><w:pPr><w:sectPr><w:type w:val="continuous"/><w:cols w:num="2"/></w:sectPr></w:pPr><w:r><w:t>Tres</w:t></w:r></w:p></w:body></w:document>"#;
        let segs = segmento(xml);
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].palabras, 2);
        assert_eq!(segs[1].palabras, 1);
    }

    #[test]
    fn segmentar_recoge_colores_e_imagenes() {
        // Solo pic:pic cuenta como imagen: una forma nativa (banda)
        // trae wp:extent pero no es una imagen del PDF.
        let xml = r#"<w:document><w:body><w:p><w:pPr><w:shd w:fill="1948A0"/></w:pPr><w:r><w:t>Pie</w:t></w:r><w:r><w:drawing><wp:inline><wp:extent cx="100" cy="100"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill/></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p><w:p><w:r><w:drawing><wp:anchor><wp:extent cx="100" cy="100"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingShape"><wps:wsp/></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r></w:p></w:body></w:document>"#;
        let segs = segmento(xml);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].palabras, 1);
        assert!(segs[0].colores.contains("1948A0"));
        assert_eq!(segs[0].imagenes_areas.len(), 1);
    }

    #[test]
    fn puntuar_pagina_perfecta_y_vacia() {
        let vacio: HashSet<String> = HashSet::new();
        let (p, faltan) = puntuar_pagina(100, 100, &[], &vacio, 2, 2);
        assert!((p - 100.0).abs() < 0.01);
        assert!(faltan.is_empty());
        let (p2, _) = puntuar_pagina(0, 0, &[], &vacio, 0, 0);
        assert!((p2 - 100.0).abs() < 0.01);
    }

    #[test]
    fn puntuar_pagina_penaliza_color_ausente() {
        let vacio: HashSet<String> = HashSet::new();
        let colores = vec!["1948A0".to_string(), "D9D9C9".to_string()];
        let (p, faltan) = puntuar_pagina(100, 100, &colores, &vacio, 0, 0);
        // Palabras 100% (50) + colores 0/2 (0) + imágenes 100% (20) = 70.
        assert!((p - 70.0).abs() < 0.01);
        assert_eq!(faltan.len(), 2);
    }

    #[test]
    fn puntuar_pagina_penaliza_palabras_faltantes() {
        let vacio: HashSet<String> = HashSet::new();
        let (p, _) = puntuar_pagina(100, 50, &[], &vacio, 0, 0);
        // Palabras 50% (25) + colores 100% (30) + imágenes 100% (20) = 75.
        assert!((p - 75.0).abs() < 0.01);
    }

    // --- Simetría del filtro del 80% (v0.42, punto 5) ---
    // La simetría NO es un umbral de área aplicado a los dos lados:
    // es la MISMA decisión del escritor en los dos lados. El escritor
    // manda al encabezado solo lo que `clasificar_imagen` dice que es
    // fondo; todo lo demás va al cuerpo y el verificador lo cuenta.
    // (El filtro por área de la v0.41 fallaba justo aquí: la foto a
    // sangre del Cosmos es contenido en línea para el escritor y el
    // verificador la excluía por área.)

    fn imagen_colocada(
        x: f32,
        y: f32,
        ancho: f32,
        alto: f32,
        id_objeto: (u32, u16),
        orden: u32,
    ) -> crate::pdf_entrada::ImagenExtraida {
        crate::pdf_entrada::ImagenExtraida {
            x,
            y,
            ancho_pt: ancho,
            alto_pt: alto,
            datos: Vec::new(),
            formato: crate::pdf_entrada::FormatoImagen::Jpeg,
            nombre: String::new(),
            id_objeto,
            orden,
            mcid: None,
            descripcion: None,
            ejes_alineados: true,
            espejo_x: false,
            espejo_y: false,
            rect_original: None,
        }
    }

    fn dibujo_raster(ancho: f32, alto: f32) -> crate::pdf_entrada::DibujoVectorial {
        crate::pdf_entrada::DibujoVectorial {
            x: 0.0,
            y: 0.0,
            ancho_pt: ancho,
            alto_pt: alto,
            color_trazo: (0, 0, 0),
            grosor_pt: 1.0,
            con_trazo: false,
            color_relleno: None,
            con_relleno: false,
            // None = va como imagen rasterizada (pic:pic en el .docx).
            forma: None,
            polilineas: Vec::new(),
            orden: 0,
            rect_original: None,
            grupo_multicolor: None,
            de_racimo: false,
        punteado: None,
        }
    }

    fn fragmento_texto(
        x: f32,
        y: f32,
        ancho: f32,
        tamano: f32,
        orden: u32,
    ) -> crate::pdf_entrada::Fragmento {
        crate::pdf_entrada::Fragmento {
            texto: "Texto".to_string(),
            x,
            y,
            tamano,
            negrita: false,
            cursiva: false,
            ancho,
            color: None,
            fuente: String::new(),
            enlace: None,
            enlace_interno: None,
            angulo: 0.0,
            vertical: false,
            nota_pie: None,
            subrayado: false,
            tachado: false,
            orden,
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

    #[test]
    fn filtro_80_foto_a_sangre_sin_texto_cuenta_en_ambos_lados() {
        // El caso del Cosmos (pp. 37, 78, 180, 209, 210): foto de
        // 622×622 sobre una página de 612×792 (MediaBox), sin texto
        // encima. Para el escritor es contenido en línea (cubre el
        // CropBox pero no el 80% del alto efectivo: 622 < 0,8×792) y
        // va al cuerpo, reescalada al ancho útil (~509×509). El lado
        // PDF la cuenta y el lado Word también: 1/1, no 1/0.
        let sin_repetir: HashMap<lopdf::ObjectId, bool> = HashMap::new();
        let imagenes = vec![imagen_colocada(0.0, 0.0, 622.0, 622.0, (1, 0), 0)];
        let dibujos = vec![dibujo_raster(622.0, 622.0)];
        assert_eq!(
            imagenes_pdf_cuentan(&imagenes, &dibujos, &[], 612.0, 792.0, &sin_repetir),
            2
        );
        assert_eq!(imagenes_docx_cuentan(&[509.0 * 509.0, 509.0 * 509.0]), 2);
    }

    #[test]
    fn filtro_80_fondo_pagina_unica_con_texto_encima_cuenta() {
        // (v0.42, punto 9 — cambia la regla del punto 5) Imagen a
        // página completa (612×792) con texto dibujado después
        // encima, en UNA sola página: el escritor ya no la manda al
        // encabezado como fondo (eso era la regla anterior); va al
        // cuerpo anclada detrás del texto (FondoPagina) y el
        // verificador la cuenta como contenido (el lado Word también
        // la cuenta: está en el cuerpo, no en el encabezado).
        let sin_repetir: HashMap<lopdf::ObjectId, bool> = HashMap::new();
        let imagenes = vec![imagen_colocada(0.0, 0.0, 612.0, 792.0, (1, 0), 0)];
        // Texto encima de la imagen (se solapa) y dibujado después.
        let fragmentos = vec![fragmento_texto(100.0, 400.0, 200.0, 12.0, 1)];
        assert_eq!(
            imagenes_pdf_cuentan(&imagenes, &[], &fragmentos, 612.0, 792.0, &sin_repetir),
            1
        );
        // El mismo objeto repetido igual en 2+ páginas sí es fondo
        // común (membrete) y no se cuenta.
        let mut repetida: HashMap<lopdf::ObjectId, bool> = HashMap::new();
        repetida.insert((1, 0), true);
        assert_eq!(
            imagenes_pdf_cuentan(&imagenes, &[], &fragmentos, 612.0, 792.0, &repetida),
            0
        );
    }

    #[test]
    fn filtro_80_fondo_dudoso_cuenta_como_contenido() {
        // Imagen a página completa con texto encima dibujado ANTES
        // (no después): el escritor no se fía, la deja en línea con
        // aviso; el verificador la cuenta como contenido.
        let sin_repetir: HashMap<lopdf::ObjectId, bool> = HashMap::new();
        let imagenes = vec![imagen_colocada(0.0, 0.0, 612.0, 792.0, (1, 0), 1)];
        let fragmentos = vec![fragmento_texto(100.0, 400.0, 200.0, 12.0, 0)];
        assert_eq!(
            imagenes_pdf_cuentan(&imagenes, &[], &fragmentos, 612.0, 792.0, &sin_repetir),
            1
        );
    }

    #[test]
    fn filtro_80_imagen_repetida_no_cuenta() {
        // Una imagen pequeña pero repetida igual en 2+ páginas es un
        // fondo común (membrete): el escritor la manda al encabezado
        // y el verificador no la cuenta, aunque por área sea pequeña.
        let mut repetida: HashMap<lopdf::ObjectId, bool> = HashMap::new();
        repetida.insert((7, 0), true);
        let imagenes = vec![imagen_colocada(50.0, 50.0, 100.0, 50.0, (7, 0), 0)];
        assert_eq!(
            imagenes_pdf_cuentan(&imagenes, &[], &[], 612.0, 792.0, &repetida),
            0
        );
    }

    #[test]
    fn filtro_80_dibujo_con_forma_nativa_no_cuenta_como_imagen() {
        // Un dibujo con forma nativa (banda, rectángulo...) no es una
        // imagen del PDF en ningún caso, tenga el área que tenga: en
        // el .docx es una forma, no un pic:pic.
        let sin_repetir: HashMap<lopdf::ObjectId, bool> = HashMap::new();
        let mut d = dibujo_raster(100.0, 100.0);
        d.forma = Some(crate::pdf_entrada::FormaNativa::Rectangulo);
        assert_eq!(
            imagenes_pdf_cuentan(&[], &[d], &[], 612.0, 792.0, &sin_repetir),
            0
        );
    }

    #[test]
    fn filtro_80_docx_cuenta_todas_las_fotos_del_segmento() {
        // El lado Word no filtra por área: una foto grande del cuerpo
        // (la foto a sangre reescalada) y una pequeña cuentan igual.
        assert_eq!(imagenes_docx_cuentan(&[509.0 * 509.0, 100.0 * 100.0]), 2);
        assert_eq!(imagenes_docx_cuentan(&[]), 0);
    }

    #[test]
    fn imagenes_repetidas_mismo_objeto_mismo_rectangulo() {
        // El pre-pase: mismo objeto y mismo rectángulo (±2 pt) en dos
        // páginas distintas = repetida. Mismo objeto con otro
        // rectángulo, o dos apariciones en la MISMA página (dos
        // mitades de un pliego partido), no es repetida.
        let repetida = imagenes_repetidas(
            [
                (1, 50.0, 50.0, 100.0, 50.0, (7, 0)),
                (2, 50.0, 50.0, 100.0, 50.0, (7, 0)),
            ]
            .into_iter(),
        );
        assert_eq!(repetida.get(&(7, 0)), Some(&true));
        let no_repetida = imagenes_repetidas(
            [
                (1, 50.0, 50.0, 100.0, 50.0, (7, 0)),
                (2, 60.0, 50.0, 100.0, 50.0, (7, 0)),
            ]
            .into_iter(),
        );
        assert_eq!(no_repetida.get(&(7, 0)), Some(&false));
        let misma_pagina = imagenes_repetidas(
            [
                (1, 50.0, 50.0, 100.0, 50.0, (7, 0)),
                (1, 50.0, 50.0, 100.0, 50.0, (7, 0)),
            ]
            .into_iter(),
        );
        assert_eq!(misma_pagina.get(&(7, 0)), Some(&false));
    }
}
