//! Doble pasada de verificación (v0.13, precisión antes que velocidad):
//! después de escribir el .docx, el motor lo vuelve a leer y lo compara
//! con el PDF original — palabras, tablas, imágenes — y lo que falte o
//! sobre va al reporte como aviso. El coste es una lectura más del
//! .docx (milisegundos frente a la conversión); un documento de 100
//! páginas sigue tardando ~2 s en vez de ~1 s.

use crate::config::Config;
use crate::pdf_entrada::{Fragmento, PaginaExtraida, PdfLeido};
use crate::documento_logico::DocumentoSalida;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::HashSet;
use std::io::Cursor;

/// Resultado de la verificación.
#[derive(Debug, Default)]
pub struct Verificacion {
    /// Palabras del PDF (fragmentos extraídos, sin contar artefactos).
    pub palabras_pdf: usize,
    /// Palabras del Word escrito (w:t de document.xml + footnotes.xml).
    pub palabras_docx: usize,
    /// Marcadores de lista quitados del texto: Word los numera solo
    /// (numbering.xml), así que no están en w:t ni deben contarse como
    /// faltantes. Es el nº de ítems de lista de la reconstrucción.
    pub marcadores_lista: usize,
    /// Tablas detectadas en el PDF.
    pub tablas_esperadas: usize,
    /// Tablas (<w:tbl>) realmente escritas en el .docx.
    pub tablas_docx: usize,
    /// Medios esperados: imágenes distintas del PDF (por id de objeto)
    /// + dibujos rasterizados + colores sólidos distintos (1×1 PNG).
    pub medios_esperados: usize,
    /// Medios (word/media/*) realmente empaquetados en el .docx.
    pub medios_docx: usize,
    /// Medios que el escritor recibió (doc.medios).
    pub medios_escritos: usize,
}

/// Cuenta las palabras (w:t) y las tablas (<w:tbl>) de un XML de Word.
/// Las palabras se cuentan por PÁRRAFO, uniendo antes todas sus
/// corridas (w:t): un superíndice va en su propia corrida ("Shih" +
/// "1" = "Shih1", 1 palabra, como en el PDF), igual que una palabra
/// partida por un cambio de formato ("Hel" + "lo" = "Hello"). Contar
/// por corrida inflaba el Word ~80 palabras en un artículo con
/// superíndices (2501.05722v1) y la verificación avisaba en falso.
/// El acumulador se vacía en cada <w:p> para no pegar la última
/// palabra de una celda con la primera de la siguiente.
fn contar_xml(xml: &str, palabras: &mut usize, tablas: &mut usize) {
    let mut lector = Reader::from_str(xml);
    lector.config_mut().trim_text(false);
    let mut en_t = false;
    let mut parrafo = String::new();
    let contar_parrafo = |parrafo: &mut String, palabras: &mut usize| {
        *palabras += parrafo.split_whitespace().count();
        parrafo.clear();
    };
    loop {
        match lector.read_event() {
            Ok(Event::Start(e)) => {
                if e.name().as_ref() == b"w:t" {
                    en_t = true;
                } else if e.name().as_ref() == b"w:tbl" {
                    *tablas += 1;
                } else if e.name().as_ref() == b"w:p" {
                    contar_parrafo(&mut parrafo, palabras);
                }
            }
            Ok(Event::Text(e)) => {
                if en_t {
                    if let Ok(t) = e.unescape() {
                        parrafo.push_str(&t);
                    }
                }
            }
            Ok(Event::End(e)) => {
                if e.name().as_ref() == b"w:t" {
                    en_t = false;
                } else if e.name().as_ref() == b"w:p" {
                    contar_parrafo(&mut parrafo, palabras);
                }
            }
            Ok(Event::Eof) => break,
            _ => {}
        }
    }
    contar_parrafo(&mut parrafo, palabras);
}

/// Textos de las líneas de una página del PDF, unidos como los cuenta
/// el Word (misma regla que la reconstrucción: hueco entre fragmentos >
/// 0.1× el tamaño de fuente = espacio; si no, se pegan — "09:45" + "–"
/// + "10:45" = 1 palabra, no 3; lo mismo "resource" + "-" +
/// "constrained"). Los pies de página (y > alto - 55) se saltan, como
/// hace agrupar_lineas: el Word los quita (el "Página N" es un campo,
/// no texto). La comparten la verificación global (palabras_pdf) y la
/// visual por página (verificacion_visual, v0.35).
pub(crate) fn lineas_texto_pagina(p: &PaginaExtraida, config: &Config) -> Vec<String> {
    let mut frags: Vec<&Fragmento> = p
            .fragmentos
            .iter()
            .filter(|f| !f.texto.trim().is_empty())
            .collect();
        let mut textos_lineas: Vec<String> = Vec::new();
        if p.rotacion == 90 || p.rotacion == 270 {
            // Página girada (v0.18): el texto se lee por columnas (x)
            // y dentro de cada columna de arriba abajo (y), como lo
            // hace reconstruir_rotados. Agrupar por y (como sin girar)
            // mezclaría columnas y el conteo saldría mal.
            frags.sort_by(|a, b| {
                a.x.partial_cmp(&b.x)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal))
            });
            let mut columnas: Vec<Vec<&Fragmento>> = Vec::new();
            for f in frags {
                if f.y > p.alto_efectivo() - config.pie_zona_pt {
                    continue; // pie de página
                }
                match columnas.last_mut() {
                    Some(ult) if (f.x - ult[0].x).abs() <= config.agrupar_columna_tol_pt => ult.push(f),
                    _ => columnas.push(vec![f]),
                }
            }
            for columna in &mut columnas {
                columna.sort_by(|a, b| {
                    a.y.partial_cmp(&b.y)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                let mut texto = String::new();
                for (k, f) in columna.iter().enumerate() {
                    if k > 0 {
                        let prev = columna[k - 1];
                        if crate::lineas::hueco_entre(prev, f) > config.espacio_factor * f.tamano {
                            texto.push(' ');
                        }
                    }
                    texto.push_str(&crate::docx_salida::sanear_texto(&f.texto, &f.fuente));
                }
                textos_lineas.push(texto);
            }
        } else {
            frags.sort_by(|a, b| {
                a.y.partial_cmp(&b.y)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
            });
            // Líneas: mismo y (±2.5 pt), como agrupar_lineas.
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
                linea.sort_by(|a, b| {
                    a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal)
                });
                let mut texto = String::new();
                for (k, f) in linea.iter().enumerate() {
                    if k > 0 {
                        let prev = linea[k - 1];
                        let hueco = f.x - (prev.x + prev.ancho);
                        if hueco > config.espacio_factor * f.tamano {
                            texto.push(' ');
                        }
                    }
                    texto.push_str(&crate::docx_salida::sanear_texto(&f.texto, &f.fuente));
                }
                textos_lineas.push(texto);
            }
        }
        // Palabras partidas por guión al final de renglón (v0.16): se
        // unen con el mismo criterio que la reconstrucción (guion
        // final + minúscula al empezar la siguiente), quitando el
        // guion y pegando sin espacio.
        let mut i = 0;
        while i + 1 < textos_lineas.len() {
            if crate::reconstruccion::guion_final_partido(&textos_lineas[i], &textos_lineas[i + 1])
            {
                let mut unido = textos_lineas[i].clone();
                unido.pop();
                unido.push_str(textos_lineas[i + 1].trim_start());
                textos_lineas[i] = unido;
                textos_lineas.remove(i + 1);
            } else {
                i += 1;
            }
        }
        textos_lineas
}

/// Palabras del PDF, contadas como las cuenta el Word (ver
/// lineas_texto_pagina). Sin la simulación de pies y guiones, un
/// programa a dos columnas marcaba ~150 palabras de más y la
/// verificación avisaba en falso.
fn palabras_pdf(pdf: &PdfLeido, config: &Config) -> usize {
    let mut palabras: Vec<String> = Vec::new();
    for p in &pdf.paginas {
        for texto in lineas_texto_pagina(p, config) {
            palabras.extend(texto.split_whitespace().map(|w| w.to_string()));
        }
    }
    palabras.len()
}

/// Palabras de UNA página del PDF, contadas como las cuenta el Word
/// (mismo criterio que palabras_pdf). La usa la verificación visual
/// por página (v0.35).
pub(crate) fn palabras_pagina(p: &PaginaExtraida, config: &Config) -> usize {
    lineas_texto_pagina(p, config)
        .iter()
        .map(|t| t.split_whitespace().count())
        .sum()
}

/// Relee el .docx escrito y lo compara con el PDF original.
/// `listas`, `tablas`, `dibujos` y `colores_fondo` vienen de la
/// reconstrucción (se pasan sueltos porque el reporte ya movió
/// parte de `ReporteReconstruccion`).
pub fn verificar(
    pdf: &PdfLeido,
    doc: &DocumentoSalida,
    listas: usize,
    tablas: usize,
    dibujos_rasterizados: usize,
    colores_fondo: &[String],
    docx: &[u8],
    config: &Config,
) -> Verificacion {
    let mut v = Verificacion::default();
    v.palabras_pdf = palabras_pdf(pdf, config);
    v.marcadores_lista = listas;
    v.tablas_esperadas = tablas;
    // Imágenes distintas del PDF (mismo XObject en varias páginas
    // cuenta una vez, como en doc.medios).
    let mut imagenes: HashSet<lopdf::ObjectId> = HashSet::new();
    for p in &pdf.paginas {
        for img in &p.imagenes {
            imagenes.insert(img.id_objeto);
        }
    }
    // Colores sólidos distintos (cada uno es un PNG 1×1 en medios).
    let mut colores: HashSet<&str> = HashSet::new();
    for c in colores_fondo {
        colores.insert(c.as_str());
    }
    v.medios_esperados = imagenes.len() + dibujos_rasterizados + colores.len();
    v.medios_escritos = doc.medios.len();
    // Relee el .docx escrito (del ZIP en memoria, sin tocar disco).
    if let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(docx)) {
        for i in 0..zip.len() {
            let mut entrada = match zip.by_index(i) {
                Ok(e) => e,
                Err(_) => continue,
            };
            let nombre = entrada.name().to_string();
            if nombre.starts_with("word/media/") {
                v.medios_docx += 1;
            } else if nombre == "word/document.xml" || nombre == "word/footnotes.xml" {
                let mut texto = String::new();
                if std::io::Read::read_to_string(&mut entrada, &mut texto).is_ok() {
                    // footnotes.xml no trae tablas; contar_xml solo
                    // suma las que encuentra.
                    contar_xml(&texto, &mut v.palabras_docx, &mut v.tablas_docx);
                }
            }
        }
    }
    v
}
