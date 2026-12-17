//! Escritura de un .docx con código nuestro: se genera el XML de Word
//! (document.xml, styles.xml, numbering.xml, footnotes.xml, header1.xml)
//! a mano y se empaqueta con el crate `zip`.
//! La lógica de conversión (qué va en cada párrafo o tabla) viene de
//! `reconstruccion`; aquí solo se serializa.

use crate::config::ModoSalida;
use crate::orden_ppr::{validar_orden_documento, PPr};
use crate::pdf_entrada::FormatoImagen;
use crate::lineas::{
    Corrida, DireccionTexto, VertAlign, direccion_fragmento, es_ltr_fuerte, es_rtl_fuerte,
};
use crate::documento_logico::{
    AlineacionCelda, Bloque, BordeMedido, BordesMedidos, Celda, DocumentoSalida, ElementoFila,
    Estilo, Fondo, Lista,
    ParrafoTexto, ParteRepetida, SegmentoRepetido, VMerge,
};
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::io::{Cursor, Write};
use zip::write::FileOptions;
use zip::CompressionMethod;

const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties" Target="docProps/app.xml"/></Relationships>"#;

/// Propiedades del documento (core.xml, v0.17, Paquete D): título,
/// autor, asunto, palabras clave y fechas del PDF (/Info + XMP). Sin
/// metadatos, queda el valor de siempre ("Documento convertido por
/// Nwish", creador "Nwish").
fn xml_core(doc: &DocumentoSalida) -> String {
    let m = &doc.metadatos;
    let titulo = m
        .titulo
        .clone()
        .unwrap_or_else(|| "Documento convertido por Nwish".to_string());
    let autor = m.autor.clone().unwrap_or_else(|| "Nwish".to_string());
    let mut s = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">"#,
    );
    s.push_str(&format!("<dc:title>{}</dc:title>", esc(&titulo)));
    s.push_str(&format!("<dc:creator>{}</dc:creator>", esc(&autor)));
    if let Some(asunto) = &m.asunto {
        s.push_str(&format!("<dc:description>{}</dc:description>", esc(asunto)));
    }
    if let Some(claves) = &m.palabras_clave {
        s.push_str(&format!("<dc:subject>{}</dc:subject>", esc(claves)));
        s.push_str(&format!("<cp:keywords>{}</cp:keywords>", esc(claves)));
    }
    if let Some(creador) = &m.creador {
        s.push_str(&format!("<cp:lastModifiedBy>{}</cp:lastModifiedBy>", esc(creador)));
    }
    if let Some(fecha) = &m.fecha_creacion {
        s.push_str(&format!(
            "<dcterms:created xsi:type=\"dcterms:W3CDTF\">{}</dcterms:created>",
            esc(fecha)
        ));
    }
    if let Some(fecha) = &m.fecha_modificacion {
        s.push_str(&format!(
            "<dcterms:modified xsi:type=\"dcterms:W3CDTF\">{}</dcterms:modified>",
            esc(fecha)
        ));
    }
    s.push_str("</cp:coreProperties>");
    s
}

const APP: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Nwish</Application></Properties>"#;

/// Estilos del documento con la fuente principal (la más usada del PDF)
/// como predeterminada y en los títulos; si no hay fuente conocida se
/// usa Calibri, el predeterminado de Word.
/// Parte de comentarios (comments.xml, v0.11): un <w:comment> por
/// anotación /Text del PDF, con su autor, su fecha y su texto. El id
/// es la posición del comentario en doc.comentarios.
fn xml_comments(doc: &DocumentoSalida) -> String {
    let mut s = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
    );
    for (id, c) in doc.comentarios.iter().enumerate() {
        let autor = if c.autor.trim().is_empty() {
            "Sin autor".to_string()
        } else {
            c.autor.clone()
        };
        s.push_str(&format!(
            r#"<w:comment w:id="{}" w:author="{}""#,
            id,
            esc(&autor)
        ));
        if !c.fecha.is_empty() {
            s.push_str(&format!(r#" w:date="{}""#, esc(&c.fecha)));
        }
        s.push_str(">");
        // El texto puede traer saltos de línea: un párrafo por línea.
        let mut hay_linea = false;
        for linea in c.texto.lines() {
            hay_linea = true;
            s.push_str("<w:p><w:r><w:t xml:space=\"preserve\">");
            s.push_str(&esc(linea));
            s.push_str("</w:t></w:r></w:p>");
        }
        if !hay_linea {
            s.push_str("<w:p/>");
        }
        s.push_str("</w:comment>");
    }
    s.push_str("</w:comments>");
    s
}

/// Estilos del documento (styles.xml): Normal, Heading 1/2/3,
/// Hyperlink, FootnoteReference, TableGrid (y CommentReference si hay
/// comentarios). `tamano_normal_pt` es el tamaño del estilo Normal:
/// 10 pt de siempre en modo fiel; en modo limpio (v0.43), el tamaño
/// de cuerpo medido del PDF, para que las corridas que omiten su
/// w:sz hereden el tamaño real del cuerpo.
fn xml_styles(
    fuente_principal: &str,
    hay_comentarios: bool,
    idioma: &str,
    tamano_normal_pt: f32,
) -> String {
    let fuente = if fuente_principal.is_empty() {
        "Calibri"
    } else {
        fuente_principal
    };
    let fuente = esc(fuente);
    // Tamaño por defecto de las corridas, en medios puntos.
    let sz_normal = medios_puntos(tamano_normal_pt);
    // Idioma del documento (v0.14): el /Lang del PDF etiquetado; si el
    // PDF no trae idioma, "es-MX" como antes.
    let lang = if idioma.is_empty() { "es-MX" } else { idioma };
    let lang = esc(lang);
    // Estilo de la referencia del comentario (el numerito que marca
    // el párrafo comentado, v0.11): solo cuando hay comentarios.
    let estilo_comentario = if hay_comentarios {
        "<w:style w:type=\"character\" w:styleId=\"CommentReference\"><w:name w:val=\"comment reference\"/><w:uiPriority w:val=\"99\"/><w:semiHidden/><w:unhideWhenUsed/><w:rPr><w:sz w:val=\"16\"/><w:szCs w:val=\"16\"/><w:vertAlign w:val=\"superscript\"/></w:rPr></w:style>"
    } else {
        ""
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:cs="{f}"/><w:sz w:val="{sz}"/><w:szCs w:val="{sz}"/><w:lang w:val="{lang}"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="120" w:line="240" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="120" w:line="240" w:lineRule="auto"/></w:pPr></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="240" w:after="120"/></w:pPr><w:rPr><w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:cs="{f}"/><w:b/><w:sz w:val="36"/><w:szCs w:val="36"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="200" w:after="100"/></w:pPr><w:rPr><w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:cs="{f}"/><w:b/><w:sz w:val="28"/><w:szCs w:val="28"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="160" w:after="80"/></w:pPr><w:rPr><w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:cs="{f}"/><w:b/><w:sz w:val="26"/><w:szCs w:val="26"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Referencia"><w:name w:val="Referencia"/><w:basedOn w:val="Normal"/><w:next w:val="Referencia"/><w:qFormat/><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/><w:ind w:left="300" w:hanging="300"/></w:pPr></w:style><w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style><w:style w:type="character" w:styleId="FootnoteReference"><w:name w:val="footnote reference"/><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:style>{estilo_comentario}<w:style w:type="table" w:default="1" w:styleId="TableGrid"><w:name w:val="Table Grid"/><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="BFBFBF"/><w:left w:val="single" w:sz="4" w:space="0" w:color="BFBFBF"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="BFBFBF"/><w:right w:val="single" w:sz="4" w:space="0" w:color="BFBFBF"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="BFBFBF"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="BFBFBF"/></w:tblBorders></w:tblPr></w:style></w:styles>"#,
        f = fuente,
        lang = lang,
        sz = sz_normal
    )
}

/// Fuente más usada del documento (por caracteres): la del PDF original.
/// Vacía si ninguna corrida trae fuente.
pub fn fuente_principal(doc: &DocumentoSalida) -> String {
    let mut conteo: HashMap<String, usize> = HashMap::new();
    let mut contar = |corridas: &[Corrida]| {
        for c in corridas {
            if !c.fuente.is_empty() {
                *conteo.entry(c.fuente.clone()).or_insert(0) += c.texto.chars().count();
            }
        }
    };
    for bloque in &doc.bloques {
        match bloque {
            Bloque::Parrafo { corridas, .. } => contar(corridas),
            Bloque::Tabla {
                encabezado, filas, ..
            } => {
                if let Some(enc) = encabezado {
                    for celda in enc {
                        for linea in &celda.lineas {
                            contar(linea);
                        }
                    }
                }
                for fila in filas {
                    for celda in fila {
                        for linea in &celda.lineas {
                            contar(linea);
                        }
                    }
                }
            }
            Bloque::Imagen { .. } => {}
            Bloque::FilaImagenes { .. } => {}
            Bloque::ImagenAnclada { .. } => {}
            Bloque::Dibujo { .. } => {}
            Bloque::Forma { .. } => {}
            Bloque::CuadroTexto { parrafos, .. } => {
                for par in parrafos {
                    contar(&par.corridas);
                }
            }
            Bloque::CambioSeccion { .. } => {}
            Bloque::CambioColumnas { .. } => {}
            Bloque::SaltoPagina => {}
            Bloque::Espaciador { .. } => {}
            Bloque::Marcador { .. } => {}
        }
    }
    for nota in &doc.notas_pie {
        contar(nota);
    }
    conteo
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map(|(f, _)| f)
        .unwrap_or_default()
}

/// Tamaño de página en puntos (1pt = 20 twips).
fn twips(puntos: f32) -> i32 {
    (puntos * 20.0).round() as i32
}

/// XML de pgSz con orientación: si la hoja es más ancha que alta, es
/// apaisada (landscape); si no, vertical.
/// Márgenes de página medidos del PDF (arriba, derecha, abajo,
/// izquierda, en puntos) como w:pgMar. Si no se midieron (0, 0, 0, 0),
/// se usa 1 pulgada, el valor anterior.
/// (v0.39) El encabezado y el pie no pueden estar más lejos del borde
/// que el margen: con márgenes de 2 pt (paneles impuestos) el 720
/// fijo (36 pt) de antes comía ~34 pt de cuerpo por arriba y por
/// abajo y el panel se derramaba a otra página (Cosmos p2 en blanco:
/// el código de barras caía a la página 2). Con márgenes normales
/// (≥36 pt) el 720 no cambia.
fn xml_pg_mar(margenes: (f32, f32, f32, f32), header_solo_fondo: bool, distancias: (Option<f32>, Option<f32>)) -> String {
    let (arriba, derecha, abajo, izquierda) = margenes;
    let (arriba, derecha, abajo, izquierda) = if margenes == (0.0, 0.0, 0.0, 0.0) {
        (72.0, 72.0, 72.0, 72.0)
    } else {
        (arriba, derecha, abajo, izquierda)
    };
    // (v0.77, R80) Header solo con fondo anclado: su párrafo
    // portador mide 1 pt (xml_header) y la distancia se pone 1 pt
    // por encima del margen superior, para que el portador no
    // empuje el cuerpo (con header=top el cuerpo empezaba 1 pt
    // tarde; con el portador sin pPr heredaba ~19 pt y empujaba
    // cabecera y título 18/27 pt en el árbol). Con texto repetido
    // en el header la distancia manda sobre su posición y no se
    // toca.
    let header = if header_solo_fondo {
        twips((arriba - 1.0).max(0.0))
    } else if let Some(d) = distancias.0 {
        twips(d.max(0.0))
    } else {
        twips(arriba).min(720)
    };
    let footer = if let Some(d) = distancias.1 {
        twips(d.max(0.0))
    } else {
        twips(abajo).min(720)
    };
    format!(
        "<w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"0\"/>",
        twips(arriba),
        twips(derecha),
        twips(abajo),
        twips(izquierda),
        header,
        footer
    )
}

/// Márgenes de la sección `seccion` (v0.45, WC): los globales del
/// documento, con el margen superior elevado al tope medido por el
/// membrete de esa sección (`doc.topes_seccion`), si lo hay. Las
/// secciones de paneles impuestos no pasan por aquí (llevan sus
/// márgenes mínimos en el propio `margenes` del bloque).
fn margenes_seccion(
    doc: &crate::documento_logico::DocumentoSalida,
    seccion: usize,
) -> (f32, f32, f32, f32) {
    let (arriba, derecha, abajo, izquierda) = doc.margenes;
    let tope = doc.topes_seccion.get(seccion).copied().unwrap_or(arriba);
    (arriba.max(tope), derecha, abajo, izquierda)
}

fn xml_pg_sz(ancho_pt: f32, alto_pt: f32) -> String {
    if ancho_pt > alto_pt {
        format!(
            "<w:pgSz w:w=\"{}\" w:h=\"{}\" w:orient=\"landscape\"/>",
            twips(ancho_pt),
            twips(alto_pt)
        )
    } else {
        format!(
            "<w:pgSz w:w=\"{}\" w:h=\"{}\"/>",
            twips(ancho_pt),
            twips(alto_pt)
        )
    }
}

/// Una imagen de página completa al inicio del documento es la portada:
/// va a sangre en su propia sección, sin encabezado ni pie. El tamaño
/// se compara con el de la primera página del PDF.
pub fn tiene_portada(doc: &DocumentoSalida) -> bool {
    let (ancho, alto) = doc.tamano_primera_pagina;
    let (ancho, alto) = if ancho > 0.0 && alto > 0.0 {
        (ancho, alto)
    } else {
        (612.0, 792.0) // Carta, si no se conoce el tamaño
    };
    match doc.bloques.first() {
        Some(Bloque::Imagen {
            ancho_pt, alto_pt, ..
        }) => *ancho_pt >= 0.8 * ancho && *alto_pt >= 0.8 * alto,
        _ => false,
    }
}

/// Escapa texto para XML.
/// Contador de caracteres de control saneados al escribir el .docx
/// (v0.11, bug crítico): se lee con `tomar_caracteres_saneados` tras
/// escribir. Un solo contador para todo el documento (todas las
/// partes pasan por `esc` o por `esc_texto_corrida`).
static CARACTERES_SANEADOS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Caracteres saneados en la última escritura del .docx (y resetea el
/// contador): los códigos de glifo ilegales en XML 1.0 que el escritor
/// mapeó a su carácter real o eliminó.
pub fn tomar_caracteres_saneados() -> usize {
    CARACTERES_SANEADOS.swap(0, std::sync::atomic::Ordering::Relaxed)
}

/// Medios huérfanos de la última escritura del .docx (v0.42, punto
/// 9): las partes de media del paquete que ningún dibujo referencia
/// (ver `auditar_medios`). Se lee con `tomar_imagenes_huerfanas`
/// tras escribir, igual que los caracteres saneados.
static MEDIOS_HUERFANOS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Imágenes huérfanas de la última escritura del .docx (y vacía la
/// lista): nombres (`imageN.ext`) de las partes de media que están
/// en el paquete sin que ningún dibujo las use.
pub fn tomar_imagenes_huerfanas() -> Vec<String> {
    match MEDIOS_HUERFANOS.lock() {
        Ok(mut g) => std::mem::take(&mut *g),
        Err(_) => Vec::new(),
    }
}

fn contar_saneado() {
    CARACTERES_SANEADOS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// ¿Es un carácter ilegal en XML 1.0? (0x00-0x1F salvo tab, salto de
/// línea y retorno; y 0xFFFE/0xFFFF.) Estos códigos llegan del PDF como
/// códigos de glifo sin decodificar —fuentes sin ToUnicode, sobre todo
/// de LaTeX— y en el XML del .docx son bytes ilegales: el archivo no
/// lo abre ni Word ni LibreOffice.
fn es_control_ilegal(c: char) -> bool {
    ((c as u32) < 0x20 && !matches!(c, '\u{0009}' | '\u{000A}' | '\u{000D}'))
        || matches!(c, '\u{FFFE}' | '\u{FFFF}')
}

/// Mapea un código de glifo de control (0x00-0x1F) a su carácter real
/// según la fuente (v0.11): las fuentes Computer Modern de TeX no
/// traen ToUnicode y sus códigos bajos son caracteres reales, no
/// bytes de control. Tablas clásicas de Knuth: OT1 para el texto
/// (CMR/CMBX/…), CMMI para la itálica matemática (griegas), CMSY para
/// los símbolos y CMEX para los delimitadores. Para cualquier otra
/// fuente solo se mapean las ligaduras conocidas (ff/fi/fl/ffi/ffl,
/// convención TeX que siguen casi todas las fuentes con codificación
/// propia). None = el código no se conoce: se elimina.
fn mapear_control(c: char, fuente: &str) -> Option<&'static str> {
    let n = c as u32;
    if !(0x00..=0x1F).contains(&n) {
        return None;
    }
    // Familia de la fuente (sin prefijo de subconjunto, si lo trae).
    let base = fuente.split('+').last().unwrap_or(fuente);
    if base.starts_with("CMMI") {
        // Itálica matemática: griegas (mayúsculas 0-10, minúsculas 11-31).
        return Some(match n {
            0x00 => "Γ",
            0x01 => "Δ",
            0x02 => "Θ",
            0x03 => "Λ",
            0x04 => "Ξ",
            0x05 => "Π",
            0x06 => "Σ",
            0x07 => "Υ",
            0x08 => "Φ",
            0x09 => "Ψ",
            0x0A => "Ω",
            0x0B => "α",
            0x0C => "β",
            0x0D => "γ",
            0x0E => "δ",
            0x0F => "ε",
            0x10 => "ζ",
            0x11 => "η",
            0x12 => "θ",
            0x13 => "ι",
            0x14 => "κ",
            0x15 => "λ",
            0x16 => "μ",
            0x17 => "ν",
            0x18 => "ξ",
            0x19 => "π",
            0x1A => "ρ",
            0x1B => "σ",
            0x1C => "τ",
            0x1D => "υ",
            0x1E => "φ",
            0x1F => "χ",
            _ => return None,
        });
    }
    if base.starts_with("CMSY") {
        // Símbolos matemáticos.
        return Some(match n {
            0x00 => "−",
            0x01 => "·",
            0x02 => "×",
            0x03 => "∗",
            0x04 => "÷",
            0x05 => "⋄",
            0x06 => "±",
            0x07 => "∓",
            0x08 => "⊕",
            0x09 => "⊖",
            0x0A => "⊗",
            0x0B => "⊘",
            0x0C => "⊙",
            0x0D => "◯",
            0x0E => "∘",
            0x0F => "∙",
            0x10 => "≍",
            0x11 => "≡",
            0x12 => "⊆",
            0x13 => "⊇",
            0x14 => "≤",
            0x15 => "≥",
            0x16 => "⪯",
            0x17 => "⪰",
            0x18 => "∼",
            0x19 => "≈",
            0x1A => "⊂",
            0x1B => "⊃",
            0x1C => "≪",
            0x1D => "≫",
            0x1E => "≺",
            0x1F => "≻",
            _ => return None,
        });
    }
    if base.starts_with("CMEX") {
        // Delimitadores y flechas grandes (0x16-0x1F no se mapean: no
        // hay certeza de su glifo y se eliminan).
        return Some(match n {
            0x00 => "(",
            0x01 => ")",
            0x02 => "[",
            0x03 => "]",
            0x04 => "{",
            0x05 => "}",
            0x06 => "⌊",
            0x07 => "⌋",
            0x08 => "⌈",
            0x09 => "⌉",
            0x0A => "⟨",
            0x0B => "⟩",
            0x0C => "|",
            0x0D => "‖",
            0x0E => "/",
            0x0F => "\\",
            0x10 => "↑",
            0x11 => "↓",
            0x12 => "↕",
            0x13 => "⇑",
            0x14 => "⇓",
            0x15 => "⇕",
            _ => return None,
        });
    }
    if base.starts_with("CMR")
        || base.starts_with("CMBX")
        || base.starts_with("CMSL")
        || base.starts_with("CMTT")
        || base.starts_with("CMSS")
        || base.starts_with("CMCSC")
        || base.starts_with("CMTI")
    {
        // Texto OT1: griegas mayúsculas (0-10), ligaduras (11-15) y
        // acentos/dígrafos (16-31).
        return Some(match n {
            0x00 => "Γ",
            0x01 => "Δ",
            0x02 => "Θ",
            0x03 => "Λ",
            0x04 => "Ξ",
            0x05 => "Π",
            0x06 => "Σ",
            0x07 => "Υ",
            0x08 => "Φ",
            0x09 => "Ψ",
            0x0A => "Ω",
            0x0B => "ff",
            0x0C => "fi",
            0x0D => "fl",
            0x0E => "ffi",
            0x0F => "ffl",
            0x10 => "ı",
            0x11 => "ȷ",
            0x12 => "`",
            0x13 => "´",
            0x14 => "ˇ",
            0x15 => "˘",
            0x16 => "¯",
            0x17 => "˚",
            0x18 => "¸",
            0x19 => "ß",
            0x1A => "æ",
            0x1B => "œ",
            0x1C => "ø",
            0x1D => "Æ",
            0x1E => "Œ",
            0x1F => "Ø",
            _ => return None,
        });
    }
    // Cualquier otra fuente: solo las ligaduras conocidas.
    match n {
        0x0B => Some("ff"),
        0x0C => Some("fi"),
        0x0D => Some("fl"),
        0x0E => Some("ffi"),
        0x0F => Some("ffl"),
        _ => None,
    }
}

/// Escapa texto para XML y sanea los caracteres de control ilegales
/// (v0.11): los que llegan aquí sin mapear se eliminan. Es la red de
/// seguridad universal: todo el texto del .docx pasa por aquí.
fn esc(texto: &str) -> String {
    let mut out = String::with_capacity(texto.len());
    for c in texto.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => {
                if es_control_ilegal(c) {
                    contar_saneado();
                } else {
                    out.push(c);
                }
            }
        }
    }
    out
}

/// Sanea un texto para XML (v0.11): los códigos de control se mapean
/// a su carácter real según la fuente (ligaduras, griegas, símbolos);
/// lo que no se conoce se elimina. Sin efectos secundarios: la
/// verificación (doble pasada) la usa para contar las palabras del
/// PDF como las contará el Word — un glifo ilegal que el Word elimina
/// no es una palabra que falte.
pub(crate) fn sanear_texto(texto: &str, fuente: &str) -> String {
    let mut saneado = String::with_capacity(texto.len());
    for c in texto.chars() {
        if es_control_ilegal(c) {
            if let Some(rep) = mapear_control(c, fuente) {
                saneado.push_str(rep);
            }
        } else {
            saneado.push(c);
        }
    }
    saneado
}

/// Escapa el texto de una corrida (v0.11): antes de escapar, los
/// códigos de control se mapean a su carácter real según la fuente
/// de la corrida (ligaduras, griegas, símbolos); lo que no se conoce
/// se elimina. Es el único sitio donde se conoce la fuente.
fn esc_texto_corrida(texto: &str, fuente: &str) -> String {
    for _ in 0..texto.chars().filter(|&c| es_control_ilegal(c)).count() {
        contar_saneado();
    }
    esc(&sanear_texto(texto, fuente))
}

/// Tamaño en medios puntos (1pt = 2 medios puntos).
fn medios_puntos(tamano_pt: f32) -> i32 {
    (tamano_pt * 2.0).round() as i32
}

/// EMU por punto (1pt = 12700 EMU).
fn emu(puntos: f32) -> i64 {
    (puntos * 12700.0).round() as i64
}

/// Relaciones del documento: ids asignados a estilos, numeración, notas,
/// encabezado, medios e hipervínculos.
struct Ctx {
    rel_medios: HashMap<usize, String>,
    rel_enlaces: HashMap<String, String>,
    rel_numbering: Option<String>,
    rel_footnotes: Option<String>,
    /// Relación a word/comments.xml (solo si hay comentarios).
    rel_comments: Option<String>,
    /// Relación a word/footer1.xml (solo si el pie trae número de
    /// página, v0.11).
    rel_footer: Option<String>,
    /// Relación a word/footer2.xml (solo si el folio alterna por
    /// paridad: pie par, v0.31).
    rel_footer_par: Option<String>,
    /// Relación a word/settings.xml (solo si hay pie par, v0.31).
    rel_settings: Option<String>,
    /// Un rId por sección del cuerpo (en el orden de
    /// doc.fondos_seccion): cada sección lleva su propio encabezado
    /// (header1.xml, header2.xml, ...) con sus fondos.
    rel_headers: Vec<String>,
    /// Encabezado vacío de primera página (solo si hay portada y fondo).
    rel_header_first: Option<String>,
    /// Pie de primera página (v0.56): solo si algún bloque repetido
    /// falta en la página 1 (titlePg) o si hay portada y el pie
    /// repetido sí está en ella.
    rel_footer_first: Option<String>,
    /// El documento trae un encabezado repetido detectado (v0.56):
    /// hay parte header de texto aunque no haya fondos.
    hay_encabezado_texto: bool,
    /// (v0.81, R109) Distancia medida del encabezado/pie repetido al
    /// borde de la página, en puntos. Desacoplada del margen: con el
    /// margen corregido sin mobiliario (51-62 pt), la distancia
    /// clásica min(margen,36) bajaría el encabezado que hoy está en
    /// su sitio. None = sin mobiliario, distancia clásica.
    distancia_header_pt: Option<f32>,
    distancia_footer_pt: Option<f32>,
    /// Algún bloque repetido falta en la primera página (v0.56): la
    /// primera sección lleva titlePg con encabezado/pie de primera
    /// página.
    primera_sin_repetido: bool,
    hay_listas: bool,
    hay_notas: bool,
    hay_fondo: bool,
    hay_portada: bool,
    /// El documento trae comentarios de anotaciones /Text (v0.11).
    hay_comentarios: bool,
    /// Listas numeradas del documento: (numId, primer valor de cada
    /// nivel) — cada inicio va como startOverride de su nivel
    /// (v0.18, v0.60 R13). None = viñetas o nivel que empieza en 1
    /// sin override explícito.
    num_ids: Vec<(u32, [Option<u32>; 3])>,
    /// Formato del número de las listas que son solo títulos
    /// (v0.37): (numId, color RRGGBB o None, tamaño en medios
    /// puntos, fuente). El número de un título de capítulo hereda
    /// el color y el tamaño del título (antes salía negro y pequeño
    /// porque el nivel decimal no trae rPr y Word usaba el formato
    /// por defecto). Solo se registra si TODOS los párrafos de ese
    /// numId son títulos; las listas del cuerpo y del índice no se
    /// tocan.
    num_titulo: Vec<(u32, Option<String>, u32, String)>,
    /// (v0.94, R149) Viñeta medida por lista y nivel:
    /// (numId, [marca por ilvl]). Solo listas de viñetas con
    /// marcador medido; cada conjunto distinto tiene su
    /// abstractNum en numbering.xml.
    vinetas: Vec<(u32, [Option<char>; 9])>,
    /// Interlineado medido en las celdas (múltiplo del sencillo de Word).
    /// 1.0 = sencillo.
    interlineado: f32,
    /// Paso entre baselines del cuerpo, como razón del tamaño de fuente
    /// (0.0 = no medido).
    paso_cuerpo: f32,
    /// Espacio después de párrafo del cuerpo, en puntos (-1.0 = no medido).
    despues_cuerpo_pt: f32,
    /// Siguiente id de control de contenido (w:sdt) de formulario
    /// (v0.15, Paquete C): los ids deben ser únicos en el documento;
    /// se lleva con Cell porque xml_corridas_parrafo recibe &Ctx.
    id_sdt: std::cell::Cell<u32>,
    /// Siguiente id de marcador interno (v0.15, Paquete C).
    id_marcador: std::cell::Cell<u32>,
    /// Espacio después entre ítems de lista, en puntos (-1.0 = no medido).
    despues_lista_pt: f32,
    /// Ancho útil máximo del documento (ancho de página menos márgenes
    /// laterales), en puntos: tope para las imágenes en línea. Antes
    /// era fijo 468 pt (6.5", el ancho útil de Carta) y encogía las
    /// imágenes de las diapositivas (página de 960 pt) a la mitad.
    ancho_util_max_pt: f32,
    /// Idioma del documento (v0.17, Paquete D): el de styles.xml. Una
    /// corrida con otro idioma lleva w:lang propio.
    idioma: String,
    /// Modo limpio (v0.43): el escritor omite el formato directo
    /// medido (espaciado, sangrías, sombreado por párrafo) y las
    /// corridas heredan la fuente y el tamaño del estilo.
    limpio: bool,
    /// Fuente principal del documento (la más usada, por caracteres):
    /// en modo limpio, una corrida con esta fuente no lleva w:rFonts.
    fuente_principal: String,
    /// Tamaño de cuerpo medido del PDF, en puntos (0.0 = no medido):
    /// en modo limpio es el tamaño del estilo Normal y la referencia
    /// para omitir el w:sz de las corridas del cuerpo.
    tamano_cuerpo_pt: f32,
}

fn construir_ctx(doc: &DocumentoSalida) -> Ctx {
    let hay_listas = doc
        .bloques
        .iter()
        .any(|b| matches!(b, Bloque::Parrafo { lista: Some(_), .. }));
    let hay_notas = !doc.notas_pie.is_empty();
    let hay_comentarios = !doc.comentarios.is_empty();
    let hay_fondo = !doc.fondos.is_empty();
    let hay_portada = tiene_portada(doc);
    // (v0.60, R13) Los inicios se fusionan por numId: el primer
    // ítem de cada nivel lleva su inicio, y el primer ítem del grupo
    // (nivel 0) no trae los de los niveles hondos, que llegan en
    // ítems posteriores. Se toma el primer Some de cada nivel en
    // orden de documento.
    let mut num_ids: Vec<(u32, [Option<u32>; 3])> = Vec::new();
    let agregar = |num_ids: &mut Vec<(u32, [Option<u32>; 3])>, l: &Lista| {
        match num_ids.iter_mut().find(|(id, _)| *id == l.num_id) {
            Some((_, inicios)) => {
                for n in 0..3 {
                    if inicios[n].is_none() {
                        inicios[n] = l.inicios[n];
                    }
                }
            }
            None => num_ids.push((l.num_id, l.inicios)),
        }
    };
    for b in &doc.bloques {
        if let Bloque::Parrafo { lista: Some(l), .. } = b {
            agregar(&mut num_ids, l);
        }
        if let Bloque::CuadroTexto { parrafos, .. } = b {
            for par in parrafos {
                if let Some(l) = par.lista {
                    agregar(&mut num_ids, &l);
                }
            }
        }
    }
    num_ids.sort_unstable_by_key(|(id, _)| *id);
    // (v0.94, R149) Viñeta medida por numId y nivel (la primera
    // vista en cada nivel manda).
    let mut vinetas: Vec<(u32, [Option<char>; 9])> = Vec::new();
    {
        let mut recoger = |l: &Lista| {
            if let Some(c) = l.vineta {
                let entrada = match vinetas.iter_mut().find(|(id, _)| *id == l.num_id) {
                    Some(e) => e,
                    None => {
                        vinetas.push((l.num_id, [None; 9]));
                        vinetas.last_mut().unwrap()
                    }
                };
                if (l.nivel as usize) < 9 && entrada.1[l.nivel as usize].is_none() {
                    entrada.1[l.nivel as usize] = Some(c);
                }
            }
        };
        for b in &doc.bloques {
            if let Bloque::Parrafo { lista: Some(l), .. } = b {
                recoger(l);
            }
            if let Bloque::CuadroTexto { parrafos, .. } = b {
                for par in parrafos {
                    if let Some(l) = par.lista {
                        recoger(&l);
                    }
                }
            }
        }
        vinetas.sort_unstable_by_key(|(id, _)| *id);
    }
    // (v0.37) Listas que son solo títulos: su número hereda el
    // formato del título. Solo si TODOS los párrafos de ese numId
    // son títulos; si alguno es del cuerpo, del índice o de un
    // cuadro de texto, no se toca (su número sigue con el formato
    // por defecto, que es el que le corresponde).
    let mut num_titulo: Vec<(u32, Option<String>, u32, String)> = Vec::new();
    {
        let mut solo_titulo: HashMap<u32, bool> = HashMap::new();
        let mut formato: HashMap<u32, (Option<String>, u32, String)> = HashMap::new();
        for b in &doc.bloques {
            match b {
                Bloque::Parrafo {
                    lista: Some(l),
                    estilo,
                    corridas,
                    ..
                } => {
                    let es_titulo = matches!(
                        estilo,
                        Estilo::Titulo1 | Estilo::Titulo2 | Estilo::Titulo3
                    );
                    let entrada = solo_titulo.entry(l.num_id).or_insert(true);
                    if !es_titulo {
                        *entrada = false;
                    } else if !formato.contains_key(&l.num_id) {
                        if let Some(f) = formato_numero_titulo(corridas) {
                            formato.insert(l.num_id, f);
                        }
                    }
                }
                Bloque::CuadroTexto { parrafos, .. } => {
                    for par in parrafos {
                        if let Some(l) = par.lista {
                            solo_titulo.insert(l.num_id, false);
                        }
                    }
                }
                _ => {}
            }
        }
        for (id, es) in solo_titulo {
            if es {
                if let Some((color, sz, fuente)) = formato.remove(&id) {
                    num_titulo.push((id, color, sz, fuente));
                }
            }
        }
        num_titulo.sort_unstable_by_key(|(id, _, _, _)| *id);
    }
    // Interlineado medido: 0.0 (no medido) se trata como el sencillo.
    let interlineado = if doc.interlineado_celdas > 0.0 {
        doc.interlineado_celdas.clamp(1.0, 2.0)
    } else {
        1.0
    };
    // Ancho útil máximo: el de la sección más ancha del documento
    // (ancho de página menos márgenes laterales). En un documento de
    // un solo formato es su ancho útil exacto; con varios formatos es
    // el mayor, y una imagen nunca se encoge por debajo de su tamaño
    // en el PDF (que cabe en su propia página).
    let mut ancho_pag_max = doc.tamano_primera_pagina.0.max(doc.tamano_ultima_seccion.0);
    for b in &doc.bloques {
        if let Bloque::CambioSeccion { ancho_pt, .. } = b {
            ancho_pag_max = ancho_pag_max.max(*ancho_pt);
        }
    }
    let ancho_util_max_pt = if ancho_pag_max > 0.0 {
        (ancho_pag_max - doc.margenes.1 - doc.margenes.3).max(100.0)
    } else {
        468.0
    };
    // (R109) Distancia del mobiliario repetido al borde: la parte
    // alta del primer segmento de encabezado (base - 1,15×tamaño,
    // que deja el glifo donde estaba) y la parte baja del último
    // de pie contra el alto de la última sección.
    let tam_segmento = |seg: &crate::documento_logico::SegmentoRepetido| -> f32 {
        seg.partes
            .iter()
            .filter_map(|p| match p {
                crate::documento_logico::ParteRepetida::Texto(c) => Some(c.tamano),
                _ => None,
            })
            .fold(0.0f32, f32::max)
    };
    let distancia_header_pt = doc
        .encabezado_repetido
        .iter()
        .map(|seg| (seg.y_mediana - 1.15 * tam_segmento(seg)).max(0.0))
        .fold(None::<f32>, |a, d| Some(a.map_or(d, |x: f32| x.min(d))))
        // Solo desacoplar si el mobiliario queda claramente fuera
        // del margen (>12 pt); si no, la distancia clásica ya lo
        // coloca bien y tocarla mueve documentos sanos (árbol).
        .filter(|d| *d < doc.margenes.0 - 12.0);
    let alto_pag = doc.tamano_ultima_seccion.1;
    let distancia_footer_pt = if alto_pag > 0.0 {
        doc.pie_repetido
            .iter()
            .map(|seg| (alto_pag - seg.y_mediana - 0.4 * tam_segmento(seg)).max(0.0))
            .fold(None::<f32>, |a, d| Some(a.map_or(d, |x: f32| x.min(d))))
            .filter(|d| *d < doc.margenes.2 - 12.0)
    } else {
        None
    };
    let mut siguiente = 2u32; // rId1 = estilos
    let mut ctx = Ctx {
        rel_medios: HashMap::new(),
        rel_enlaces: HashMap::new(),
        rel_numbering: None,
        rel_footnotes: None,
        rel_comments: None,
        rel_footer: None,
        rel_footer_par: None,
        rel_settings: None,
        rel_headers: Vec::new(),
        rel_header_first: None,
        rel_footer_first: None,
        hay_encabezado_texto: !doc.encabezado_repetido.is_empty(),
        distancia_header_pt,
        distancia_footer_pt,
        primera_sin_repetido: doc.primera_sin_repetido,
        hay_listas,
        hay_notas,
        hay_fondo,
        hay_portada,
        hay_comentarios,
        num_ids,
        num_titulo,
        vinetas,
        interlineado,
        paso_cuerpo: doc.paso_cuerpo,
        despues_cuerpo_pt: doc.despues_cuerpo_pt,
        despues_lista_pt: doc.despues_lista_pt,
        ancho_util_max_pt,
        idioma: doc
            .idioma
            .clone()
            .unwrap_or_else(|| "es-MX".to_string()),
        id_sdt: std::cell::Cell::new(1),
        id_marcador: std::cell::Cell::new(1),
        // (v0.43) Modo limpio: el pase de reconstrucción ya quitó lo
        // posicional; el escritor omite además el formato directo.
        limpio: doc.modo == ModoSalida::Limpio,
        fuente_principal: fuente_principal(doc),
        tamano_cuerpo_pt: doc.tamano_cuerpo_pt,
    };
    if hay_listas {
        ctx.rel_numbering = Some(format!("rId{}", siguiente));
        siguiente += 1;
    }
    if hay_notas {
        ctx.rel_footnotes = Some(format!("rId{}", siguiente));
        siguiente += 1;
    }
    if hay_comentarios {
        ctx.rel_comments = Some(format!("rId{}", siguiente));
        siguiente += 1;
    }
    if doc.pie_numero.is_some() || !doc.pie_repetido.is_empty() {
        ctx.rel_footer = Some(format!("rId{}", siguiente));
        siguiente += 1;
    }
    // (v0.56) El folio alterna por paridad cuando lo hace el folio
    // suelto (pie_numero_par) o cuando el pie repetido alterna de
    // lado (alineacion_par): en ambos casos hay pie par y settings.
    if doc.pie_numero_par.is_some()
        || doc
            .pie_repetido
            .iter()
            .any(|s| s.alineacion_par.is_some())
    {
        ctx.rel_footer_par = Some(format!("rId{}", siguiente));
        siguiente += 1;
        ctx.rel_settings = Some(format!("rId{}", siguiente));
        siguiente += 1;
    }
    if hay_fondo || !doc.encabezado_repetido.is_empty() {
        // Una relación por sección del cuerpo (header1.xml,
        // header2.xml, ...). Si por algún motivo no hay lista de
        // secciones, una sola con todos los fondos (como antes). Sin
        // fondos, una sola parte con el texto repetido.
        let n_secciones = if doc.fondos_seccion.is_empty() {
            1
        } else {
            doc.fondos_seccion.len()
        };
        for _ in 0..n_secciones {
            ctx.rel_headers.push(format!("rId{}", siguiente));
            siguiente += 1;
        }
    }
    // (v0.56) Primera página distinta: el encabezado/pie de primera
    // página existe si hay portada con fondo (como antes), si algún
    // bloque repetido falta en la página 1 (titlePg), o si hay
    // portada y el encabezado repetido sí está en ella (la portada
    // lo muestra, pero sin el membrete).
    let encabezado_en_primera = doc.encabezado_repetido.iter().any(|s| s.en_primera);
    let pie_en_primera = doc.pie_repetido.iter().any(|s| s.en_primera);
    if (hay_fondo && hay_portada)
        || doc.primera_sin_repetido
        || (hay_portada && encabezado_en_primera)
    {
        ctx.rel_header_first = Some(format!("rId{}", siguiente));
        siguiente += 1;
    }
    if doc.primera_sin_repetido || (hay_portada && pie_en_primera) {
        ctx.rel_footer_first = Some(format!("rId{}", siguiente));
        siguiente += 1;
    }
    for (i, _) in doc.medios.iter().enumerate() {
        ctx.rel_medios.insert(i, format!("rId{}", siguiente));
        siguiente += 1;
    }
    // URIs únicas de todas las corridas (párrafos, celdas, notas).
    let mut uris: Vec<String> = Vec::new();
    let mut recoge = |corridas: &[Corrida]| {
        for c in corridas {
            if let Some(u) = &c.enlace {
                if !uris.contains(u) {
                    uris.push(u.clone());
                }
            }
        }
    };
    for b in &doc.bloques {
        match b {
            Bloque::Parrafo { corridas, .. } => recoge(corridas),
            Bloque::Tabla { encabezado, filas, .. } => {
                for cel in encabezado.iter().flatten().chain(filas.iter().flatten()) {
                    for linea in &cel.lineas {
                        recoge(linea);
                    }
                }
            }
            Bloque::Imagen { .. } => {}
            Bloque::FilaImagenes { .. } => {}
            Bloque::ImagenAnclada { .. } => {}
            Bloque::Dibujo { .. } => {}
            Bloque::Forma { .. } => {}
            Bloque::CuadroTexto { parrafos, .. } => {
                for par in parrafos {
                    recoge(&par.corridas);
                }
            }
            Bloque::CambioSeccion { .. } => {}
            Bloque::CambioColumnas { .. } => {}
            Bloque::SaltoPagina => {}
            Bloque::Espaciador { .. } => {}
            Bloque::Marcador { .. } => {}
        }
    }
    for nota in &doc.notas_pie {
        recoge(nota);
    }
    for u in uris {
        ctx.rel_enlaces.insert(u, format!("rId{}", siguiente));
        siguiente += 1;
    }
    ctx
}

fn xml_content_types(ctx: &Ctx) -> String {
    let mut s = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="jpeg" ContentType="image/jpeg"/><Default Extension="jpg" ContentType="image/jpeg"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#,
    );
    if ctx.hay_listas {
        s.push_str(r#"<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>"#);
    }
    if ctx.hay_notas {
        s.push_str(r#"<Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/>"#);
    }
    if ctx.hay_comentarios {
        s.push_str(r#"<Override PartName="/word/comments.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"/>"#);
    }
    if ctx.rel_footer.is_some() {
        s.push_str(r#"<Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/>"#);
    }
    if ctx.rel_footer_par.is_some() {
        s.push_str(r#"<Override PartName="/word/footer2.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/>"#);
    }
    if ctx.rel_settings.is_some() {
        s.push_str(r#"<Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>"#);
    }
    if ctx.hay_fondo || ctx.hay_encabezado_texto {
        // Un encabezado por sección del cuerpo (header1.xml,
        // header2.xml, ...), cada uno con sus fondos y/o su texto.
        let n = if ctx.rel_headers.is_empty() {
            1
        } else {
            ctx.rel_headers.len()
        };
        for k in 1..=n {
            s.push_str(&format!(
                r#"<Override PartName="/word/header{}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/>"#,
                k
            ));
        }
    }
    if ctx.rel_header_first.is_some() {
        s.push_str(r#"<Override PartName="/word/headerFirst.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/>"#);
    }
    if ctx.rel_footer_first.is_some() {
        s.push_str(r#"<Override PartName="/word/footerFirst.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/>"#);
    }
    s.push_str(r#"<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/></Types>"#);
    s
}

fn xml_document_rels(doc: &DocumentoSalida, ctx: &Ctx) -> String {
    let mut s = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    s.push_str(r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#);
    if let Some(r) = &ctx.rel_numbering {
        s.push_str(&format!(
            r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>"#,
            r
        ));
    }
    if let Some(r) = &ctx.rel_footnotes {
        s.push_str(&format!(
            r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="footnotes.xml"/>"#,
            r
        ));
    }
    if let Some(r) = &ctx.rel_comments {
        s.push_str(&format!(
            r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="comments.xml"/>"#,
            r
        ));
    }
    if let Some(r) = &ctx.rel_footer {
        s.push_str(&format!(
            r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/>"#,
            r
        ));
    }
    if let Some(r) = &ctx.rel_footer_par {
        s.push_str(&format!(
            r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer2.xml"/>"#,
            r
        ));
    }
    if let Some(r) = &ctx.rel_settings {
        s.push_str(&format!(
            r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/>"#,
            r
        ));
    }
    for (k, r) in ctx.rel_headers.iter().enumerate() {
        s.push_str(&format!(
            r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header{}.xml"/>"#,
            r,
            k + 1
        ));
    }
    if let Some(r) = &ctx.rel_header_first {
        s.push_str(&format!(
            r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="headerFirst.xml"/>"#,
            r
        ));
    }
    if let Some(r) = &ctx.rel_footer_first {
        s.push_str(&format!(
            r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footerFirst.xml"/>"#,
            r
        ));
    }
    for (i, medio) in doc.medios.iter().enumerate() {
        let rid = &ctx.rel_medios[&i];
        let ext = match medio.formato {
            FormatoImagen::Jpeg => "jpg",
            FormatoImagen::Png => "png",
        };
        s.push_str(&format!(
            r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image{}.{}"/>"#,
            rid, i, ext
        ));
    }
    for (uri, rid) in &ctx.rel_enlaces {
        s.push_str(&format!(
            r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="{}" TargetMode="External"/>"#,
            rid,
            esc(uri)
        ));
    }
    s.push_str("</Relationships>");
    s
}

/// Parte gráfica (DrawingML) de una imagen.
fn xml_grafico(
    rel_id: &str,
    ancho_pt: f32,
    alto_pt: f32,
    id_dibujo: u32,
    descripcion: Option<&str>,
) -> String {
    let cx = emu(ancho_pt);
    let cy = emu(alto_pt);
    // Texto alternativo (/Alt del PDF, v0.14): va en pic:cNvPr, que es
    // donde Word muestra la descripción de la imagen.
    let descr = match descripcion {
        Some(d) if !d.is_empty() => format!(" descr=\"{}\"", esc(d)),
        _ => String::new(),
    };
    format!(
        r##"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="{id}" name="Imagen {id}"{descr}/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rel}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>"##,
        id = id_dibujo,
        rel = rel_id,
        cx = cx,
        cy = cy,
        descr = descr
    )
}

/// Dibujo en línea (dentro del flujo del texto).
fn xml_dibujo_en_linea(
    rel_id: &str,
    ancho_pt: f32,
    alto_pt: f32,
    id_dibujo: u32,
    descripcion: Option<&str>,
) -> String {
    let cx = emu(ancho_pt);
    let cy = emu(alto_pt);
    // La descripción va también en wp:docPr (además de pic:cNvPr):
    // LibreOffice la lee de ahí.
    let descr = match descripcion {
        Some(d) if !d.is_empty() => format!(" descr=\"{}\"", esc(d)),
        _ => String::new(),
    };
    format!(
        r#"<w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="{id}" name="Imagen {id}"{descr}/><wp:cNvGraphicFramePr/>{grafico}</wp:inline></w:drawing>"#,
        cx = cx,
        cy = cy,
        id = id_dibujo,
        descr = descr,
        grafico = xml_grafico(rel_id, ancho_pt, alto_pt, id_dibujo, descripcion)
    )
}

/// Dibujo anclado detrás del texto (para el membrete del encabezado),
/// en su posición de la página (desde la esquina superior-izquierda).
fn xml_dibujo_anclado(
    rel_id: &str,
    x_pt: f32,
    y_pt: f32,
    ancho_pt: f32,
    alto_pt: f32,
    id_dibujo: u32,
) -> String {
    let cx = emu(ancho_pt);
    let cy = emu(alto_pt);
    let ox = emu(x_pt);
    let oy = emu(y_pt);
    format!(
        r#"<w:drawing><wp:anchor xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="0" behindDoc="1" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="page"><wp:posOffset>{ox}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>{oy}</wp:posOffset></wp:positionV><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapNone/><wp:docPr id="{id}" name="Membrete"/><wp:cNvGraphicFramePr/>{grafico}</wp:anchor></w:drawing>"#,
        ox = ox,
        oy = oy,
        cx = cx,
        cy = cy,
        id = id_dibujo,
        grafico = xml_grafico(rel_id, ancho_pt, alto_pt, id_dibujo, None)
    )
}

/// Dibujo anclado DELANTE del texto (para un dibujo de vectores
/// rasterizado, v0.9), en su posición absoluta de la página (desde la
/// esquina superior-izquierda). A diferencia del membrete del
/// encabezado, este va delante: una flecha o una llave de diagrama no
/// debe quedar tapada por el texto.
/// `ancla_parrafo` (v0.54, REGLA 2): true = el ancla es relativa al
/// párrafo portador (positionH relativeFrom="margin", positionV
/// relativeFrom="paragraph") y x_pt/y_pt son desplazamientos desde
/// ese párrafo, como las imágenes agrupadas ancladas de la v0.54;
/// false = ancla absoluta de página (lo de siempre, diapositivas).
fn xml_dibujo_anclado_cuerpo(
    rel_id: &str,
    x_pt: f32,
    y_pt: f32,
    ancho_pt: f32,
    alto_pt: f32,
    id_dibujo: u32,
    ancla_parrafo: bool,
) -> String {
    let cx = emu(ancho_pt);
    let cy = emu(alto_pt);
    let ox = emu(x_pt);
    let oy = emu(y_pt);
    let (rel_h, rel_v) = if ancla_parrafo {
        ("margin", "paragraph")
    } else {
        ("page", "page")
    };
    format!(
        r#"<w:drawing><wp:anchor xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="{id}" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="{rel_h}"><wp:posOffset>{ox}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="{rel_v}"><wp:posOffset>{oy}</wp:posOffset></wp:positionV><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapNone/><wp:docPr id="{id}" name="Dibujo {id}"/><wp:cNvGraphicFramePr/>{grafico}</wp:anchor></w:drawing>"#,
        ox = ox,
        oy = oy,
        cx = cx,
        cy = cy,
        id = id_dibujo,
        grafico = xml_grafico(rel_id, ancho_pt, alto_pt, id_dibujo, None)
    )
}

/// Foto anclada DELANTE del texto (v0.40): mismo patrón que
/// `xml_dibujo_anclado_cuerpo` (wp:anchor con posición absoluta de
/// página, behindDoc=0, wrapNone), pero con el gráfico de imagen
/// (pic) y su descripción, no el de dibujo. `detras` (v0.42, punto
/// 9): true solo para el fondo de una sola página — se escribe
/// behindDoc=1, como las bandas con `detras` de Forma, para que el
/// texto que se le monta encima quede visible.
/// `ancla_parrafo` (v0.43, Trabajador B): true = el ancla es
/// relativa al párrafo portador (positionH relativeFrom="margin",
/// positionV relativeFrom="paragraph") y x_pt/y_pt son
/// desplazamientos desde ese párrafo, no coordenadas de página.
/// false = ancla absoluta de página (lo de siempre).
fn xml_imagen_anclada(
    rel_id: &str,
    x_pt: f32,
    y_pt: f32,
    ancho_pt: f32,
    alto_pt: f32,
    id_dibujo: u32,
    descripcion: Option<&str>,
    detras: bool,
    ancla_parrafo: bool,
) -> String {
    let cx = emu(ancho_pt);
    let cy = emu(alto_pt);
    let ox = emu(x_pt);
    let oy = emu(y_pt);
    let detras_xml = if detras { "1" } else { "0" };
    let (rel_h, rel_v) = if ancla_parrafo {
        ("margin", "paragraph")
    } else {
        ("page", "page")
    };
    format!(
        r#"<w:drawing><wp:anchor xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="{id}" behindDoc="{detras_xml}" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="{rel_h}"><wp:posOffset>{ox}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="{rel_v}"><wp:posOffset>{oy}</wp:posOffset></wp:positionV><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapNone/><wp:docPr id="{id}" name="Imagen {id}"/><wp:cNvGraphicFramePr/>{grafico}</wp:anchor></w:drawing>"#,
        ox = ox,
        oy = oy,
        cx = cx,
        cy = cy,
        id = id_dibujo,
        grafico = xml_grafico(rel_id, ancho_pt, alto_pt, id_dibujo, descripcion)
    )
}

/// Extensión de una forma LÍNEA (v0.10): el lado nulo de una línea
/// recta (alto 0 en una horizontal, ancho 0 en una vertical) va con
/// el grosor del trazo, no con 1 EMU: LibreOffice gira 90° una
/// línea vertical de 1 EMU de ancho (la dibuja horizontal) y la
/// caja de la forma debe contener su trazo. `ext_*` es la extensión
/// en el .docx (capada en línea); `caja_*` es la caja original del
/// trazado, que es la que decide si la línea es horizontal o
/// vertical.
fn extension_linea(
    ext_ancho_pt: f32,
    ext_alto_pt: f32,
    caja_ancho_pt: f32,
    caja_alto_pt: f32,
    grosor_pt: f32,
) -> (i64, i64) {
    let g = emu(grosor_pt).max(1);
    if caja_alto_pt < 0.5 {
        (emu(ext_ancho_pt).max(1), g)
    } else if caja_ancho_pt < 0.5 {
        (g, emu(ext_alto_pt).max(1))
    } else {
        (emu(ext_ancho_pt).max(1), emu(ext_alto_pt).max(1))
    }
}

/// Contenido de un w:txbxContent con los párrafos de texto dentro
/// de una forma (v0.60, R12): los mismos argumentos de xml_parrafo
/// que xml_cuadro_texto_grafico (sin antes/después ni sangrías: el
/// texto vive dentro de la forma). Vacío si no hay párrafos.
fn xml_texto_dentro(parrafos: &[ParrafoTexto], ctx: &Ctx) -> String {
    let mut contenido = String::new();
    for par in parrafos {
        contenido.push_str(&xml_parrafo(
            &par.corridas,
            par.estilo,
            par.lista,
            0.0,
            -1.0,
            par.centrado,
            false,
            0.0,
            None,
            false,
            None,
            None,
            None,
            false,
            0.0,
            false,
            ctx,
            false,
            &[],
            &[],
            None,
            true,
        ));
    }
    contenido
}

/// Gráfico DrawingML de una forma nativa de Word (v0.10):
/// WordProcessingShape (wps:wsp) con su geometría, su línea y su
/// relleno. `id_dibujo` es el identificador único del dibujo.
/// La línea recta va como prstGeom "line" (el sentido lo da flipH/
/// flipV en el xfrm, medidos de la polilínea); el rectángulo y la
/// elipse como prstGeom "rect"/"ellipse"; el triángulo como custGeom
/// con sus tres esquinas exactas (el preset "triangle" es solo el
/// isósceles hacia arriba). La extensión (ext_ancho/alto_pt) es la
/// del dibujo en el .docx (en línea puede ir capada al ancho útil);
/// la caja (caja_ancho/alto_pt) es la original del trazado y es la
/// que normaliza los puntos del triángulo (0..100000) y decide si
/// una línea es horizontal o vertical. Para una línea, el lado nulo
/// de la extensión va con el grosor del trazo (ver
/// extension_linea), no con 1 EMU.
/// `contenido` (v0.60, R12) es el texto dentro de la forma, ya
/// renderizado (ver xml_texto_dentro): si no está vacío, la forma
/// lleva txBox="1" y un wps:txbx con ese contenido ANTES de
/// bodyPr (v0.76, R73: el esquema CT_WordprocessingShape exige
/// cNvPr, cNvSpPr, spPr, style, txbx, bodyPr; hasta v0.75 salía
/// bodyPr antes de txbx y Word real podía dejar la forma vacía).
/// (v0.66, R46) Rotación de un rectángulo o elipse girados:
/// (lado_a_pt, lado_b_pt, grados) con los lados reales de la forma
/// sin girar, o None si va alineada a los ejes (emisión de siempre).
/// El rectángulo se reconoce por sus 4 esquinas (es_rectangulo ya
/// era invariante a rotación; la emisión lo enderezaba en su caja
/// envolvente y cambiaba la figura). La elipse, por sus ejes
/// principales. Word gira la forma sobre su centro con rot en el
/// xfrm (60000avos de grado, sentido horario con y hacia abajo,
/// como el PDF): el centro de la caja envolvente es el centro de
/// la forma, así que conservar el centro conserva la posición.
fn rotacion_forma(
    forma: crate::pdf_entrada::FormaNativa,
    polilineas: &[Vec<(f32, f32)>],
) -> Option<(f32, f32, f32)> {
    use crate::pdf_entrada::FormaNativa;
    let p = polilineas.first()?;
    let (lado_a, lado_b, mut grados) = match forma {
        FormaNativa::Rectangulo => {
            let mut pts: Vec<(f32, f32)> = p.clone();
            if pts.len() > 1
                && (pts[0].0 - pts[pts.len() - 1].0).abs() <= 0.05
                && (pts[0].1 - pts[pts.len() - 1].1).abs() <= 0.05
            {
                pts.pop();
            }
            pts.dedup_by(|a, b| {
                ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt() <= 0.01
            });
            if pts.len() != 4 {
                return None;
            }
            let a = (pts[1].0 - pts[0].0, pts[1].1 - pts[0].1);
            let b = (pts[2].0 - pts[1].0, pts[2].1 - pts[1].1);
            (
                (a.0 * a.0 + a.1 * a.1).sqrt(),
                (b.0 * b.0 + b.1 * b.1).sqrt(),
                a.1.atan2(a.0).to_degrees(),
            )
        }
        FormaNativa::Elipse => {
            let (grados, ru, rv) =
                crate::pdf_entrada_dibujos::geometria_elipse(p)?;
            (2.0 * ru, 2.0 * rv, grados)
        }
        _ => return None,
    };
    while grados > 90.0 {
        grados -= 180.0;
    }
    while grados <= -90.0 {
        grados += 180.0;
    }
    if grados.abs() <= 0.5 || lado_a < 1.0 || lado_b < 1.0 {
        return None;
    }
    Some((lado_a, lado_b, grados))
}

/// (v0.73, R59) Radio de esquina de una «pastilla»: qué pasa — el
/// PDF dibuja un rectángulo redondeado como un contorno de cientos
/// de puntos (las curvas aplanadas a polilínea); por qué importa —
/// emitirlo tal cual infla el .docx y deja la caja como polígono
/// no editable como forma. Si TODOS los puntos caen sobre un lado
/// recto o sobre el arco de su esquina (±0,6 pt) con un mismo
/// radio, devuelve ese radio en pt y la forma se emite como
/// 4 lados + 4 arcos (arcTo). Abstención (None) ante cualquier
/// duda: la forma sigue como forma libre, como hasta ahora.
/// `pts` va sin el punto de cierre repetido y en coordenadas de
/// la caja (0..ancho, 0..alto). Se exige evidencia de arco
/// (puntos fuera de los lados en las cuatro esquinas) para no
/// redondear un rectángulo de esquinas vivas, y se elige el radio
/// de menor desviación máxima, no el primero que encaja.
fn radio_pastilla(pts: &[(f32, f32)], ancho: f32, alto: f32) -> Option<f32> {
    crate::pdf_entrada_dibujos::radio_esquina_medida(pts, ancho, alto)
}

/// (v0.94, R145) Radio medido de un contorno único cerrado que es
/// un rectángulo redondeado, sea pastilla/estadio (forma libre,
/// R59) o redondeado normal: qué pasa — el redondeado normal se
/// clasifica Rectangulo al leer (`es_rectangulo_redondeado`) y
/// salía `prst="rect"` con las esquinas vivas, tirando el radio;
/// por qué — la medición de radio solo corría en la rama Libre,
/// a la que solo llega el estadio (sin tramo recto en los lados
/// cortos). La misma medición vale para todo contorno redondeado:
/// si encaja con un radio único (±0,6 pt, arcos en las cuatro
/// esquinas), ese radio manda; si no, None y la forma sigue como
/// estaba (rect de esquinas vivas o forma libre).
fn radio_redondeado(polilineas: &[Vec<(f32, f32)>], ancho: f32, alto: f32) -> Option<f32> {
    if polilineas.len() != 1 {
        return None;
    }
    let mut v = polilineas[0].clone();
    if v.len() > 2
        && (v[0].0 - v[v.len() - 1].0).abs() <= 0.05
        && (v[0].1 - v[v.len() - 1].1).abs() <= 0.05
    {
        v.pop();
        radio_pastilla(&v, ancho, alto)
    } else {
        None
    }
}

fn geom_pastilla(radio_pt: f32, ancho_pt: f32, alto_pt: f32) -> String {
    let adj = ((radio_pt / ancho_pt.min(alto_pt)) * 100000.0)
        .round()
        .clamp(0.0, 50000.0) as i64;
    // (v0.76, R77) Extremos totalmente redondos: un radio a
    // menos del 2 % del estadio (adj 49910 medido) es el estadio
    // con el aplanado de curvas del PDF, no un radio menor
    // deliberado: se emite adj=50000 exacto.
    let adj = if adj >= 49000 { 50000 } else { adj };
    format!(
        "<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val {adj}\"/></a:avLst></a:prstGeom>"
    )
}

/// (v0.74, R69) Preset de un contorno cerrado simple: rombo
/// (4 esquinas en los puntos medios de los lados) o triángulo
/// (3 esquinas: ápice arriba y base abajo, con adj = fracción x
/// del ápice). Tolerancia 3 % de la caja (mín. 1,5 pt): si el
/// contorno no encaja, None y sigue forma libre custGeom con
/// sus coordenadas exactas. `pts` sin cierre repetido, en
/// coordenadas de la caja.
fn preset_contorno(pts: &[(f32, f32)], ancho: f32, alto: f32) -> Option<String> {
    if ancho <= 2.0 || alto <= 2.0 {
        return None;
    }
    // Esquinas: puntos donde la dirección gira de verdad (los
    // puntos intermedios de un lado recto no son esquina).
    let n = pts.len();
    if n < 3 || n > 200 {
        return None;
    }
    let mut esquinas: Vec<(f32, f32)> = Vec::new();
    for i in 0..n {
        let a = pts[(i + n - 1) % n];
        let b = pts[i];
        let c = pts[(i + 1) % n];
        let (v1, v2) = ((b.0 - a.0, b.1 - a.1), (c.0 - b.0, c.1 - b.1));
        let (l1, l2) = (
            (v1.0.powi(2) + v1.1.powi(2)).sqrt(),
            (v2.0.powi(2) + v2.1.powi(2)).sqrt(),
        );
        if l1 < 0.01 || l2 < 0.01 {
            continue;
        }
        let coseno = (v1.0 * v2.0 + v1.1 * v2.1) / (l1 * l2);
        if coseno < 0.98 {
            esquinas.push(b);
        }
    }
    let tol_x = (ancho * 0.03).max(1.5);
    let tol_y = (alto * 0.03).max(1.5);
    let cerca = |p: (f32, f32), x: f32, y: f32| (p.0 - x).abs() <= tol_x && (p.1 - y).abs() <= tol_y;
    match esquinas.len() {
        4 => {
            // Rombo: esquinas en los puntos medios de cada lado.
            let medios = [
                (ancho / 2.0, 0.0),
                (ancho, alto / 2.0),
                (ancho / 2.0, alto),
                (0.0, alto / 2.0),
            ];
            if medios
                .iter()
                .all(|&(x, y)| esquinas.iter().any(|&p| cerca(p, x, y)))
            {
                return Some(
                    "<a:prstGeom prst=\"diamond\"><a:avLst/></a:prstGeom>".to_string(),
                );
            }
            None
        }
        3 => {
            // Triángulo: ápice en el lado superior y base en el
            // inferior (esquinas de la base en los extremos).
            let apice = esquinas.iter().find(|p| p.1.abs() <= tol_y)?;
            let base: Vec<&(f32, f32)> = esquinas
                .iter()
                .filter(|p| (p.1 - alto).abs() <= tol_y)
                .collect();
            if base.len() == 2
                && base.iter().any(|p| p.0.abs() <= tol_x)
                && base.iter().any(|p| (p.0 - ancho).abs() <= tol_x)
            {
                let adj = ((apice.0 / ancho) * 100000.0).round().clamp(0.0, 100000.0) as i64;
                return Some(format!(
                    "<a:prstGeom prst=\"triangle\"><a:avLst><a:gd name=\"adj\" fmla=\"val {adj}\"/></a:avLst></a:prstGeom>"
                ));
            }
            None
        }
        _ => None,
    }
}

/// (v0.73, R62) Anillo: qué pasa — un borde grueso pintado en el
/// PDF como relleno entre dos contornos cerrados (uno dentro del
/// otro, a pocos pt) salía como dos caminos rellenos y el de
/// dentro tapaba el interior de la forma; por qué — Word rellena
/// cada a:path por separado. Si hay exactamente dos contornos
/// cerrados anidados con margen uniforme de 0,1 a 5 pt, con
/// relleno y sin trazo previo, se emite un solo contorno (el de
/// dentro llevado a la mitad del margen) con trazo del color del
/// relleno y grosor el margen: el anillo pintado ocupa el mismo
/// sitio y el interior queda libre. Devuelve el contorno medio
/// en coordenadas de la caja y el grosor; None = abstención.
fn contorno_anillo(
    polilineas: &[Vec<(f32, f32)>],
) -> Option<(Vec<(f32, f32)>, f32)> {
    if polilineas.len() != 2 {
        return None;
    }
    let caja = |p: &[(f32, f32)]| {
        p.iter().fold(
            (f32::MAX, f32::MAX, f32::MIN, f32::MIN),
            |c, q| (c.0.min(q.0), c.1.min(q.1), c.2.max(q.0), c.3.max(q.1)),
        )
    };
    let cerrado = |p: &[(f32, f32)]| {
        p.len() > 2
            && ((p[0].0 - p[p.len() - 1].0).powi(2) + (p[0].1 - p[p.len() - 1].1).powi(2))
                .sqrt()
                <= 0.05
    };
    if !polilineas.iter().all(|p| cerrado(p)) {
        return None;
    }
    let (a, b) = (caja(&polilineas[0]), caja(&polilineas[1]));
    let (fuera, dentro, i_dentro) = if (a.2 - a.0) * (a.3 - a.1) >= (b.2 - b.0) * (b.3 - b.1) {
        (a, b, 1)
    } else {
        (b, a, 0)
    };
    // Márgenes por lado: pequeños y parecidos entre sí (un borde,
    // no un panel con otro dibujo dentro).
    let m = [
        dentro.0 - fuera.0,
        dentro.1 - fuera.1,
        fuera.2 - dentro.2,
        fuera.3 - dentro.3,
    ];
    let medio = m.iter().sum::<f32>() / 4.0;
    if m.iter().any(|&v| !(0.1..=5.0).contains(&v))
        || m.iter().any(|&v| (v - medio).abs() > 1.0_f32.max(0.5 * medio))
    {
        return None;
    }
    // Contorno medio: el de dentro, llevado linealmente de su
    // caja a la caja mitad entre la suya y la de fuera.
    let mitad = (
        (fuera.0 + dentro.0) / 2.0,
        (fuera.1 + dentro.1) / 2.0,
        (fuera.2 + dentro.2) / 2.0,
        (fuera.3 + dentro.3) / 2.0,
    );
    let (wd, hd) = ((dentro.2 - dentro.0).max(0.01), (dentro.3 - dentro.1).max(0.01));
    let pts: Vec<(f32, f32)> = polilineas[i_dentro]
        .iter()
        .map(|&(x, y)| {
            (
                mitad.0 + (x - dentro.0) / wd * (mitad.2 - mitad.0),
                mitad.1 + (y - dentro.1) / hd * (mitad.3 - mitad.1),
            )
        })
        .collect();
    Some((pts, medio))
}

/// (v0.77, R84) Punteada hecha de rectángulos pequeños: qué pasa
/// — una divisoria punteada o el borde punteado de un recuadro
/// llegan como decenas de rectángulos rellenos agrupados en una
/// forma libre; por qué importa — emitida como custGeom de
/// muchos subcaminos no se veía en el render (medido: 0 píxeles
/// en WordCraft y LibreOffice), mientras que como línea/rect
/// con prstDash se ve y sigue editable. Reconoce: fila o
/// columna de rectángulos alineados con huecos regulares, o
/// perímetro de un recuadro. Devuelve (es_rect, trazo, hueco,
/// grosor) medidos de los rectángulos.
fn punteada_de_rectangulos(
    polilineas: &[Vec<(f32, f32)>],
    ancho: f32,
    alto: f32,
) -> Option<(bool, f32, f32, f32)> {
    if polilineas.len() < 8 {
        return None;
    }
    let mut rects: Vec<(f32, f32, f32, f32)> = Vec::new();
    for p in polilineas {
        if p.len() < 4 || p.len() > 6 {
            return None;
        }
        let (mut x0, mut y0, mut x1, mut y1) =
            (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for q in p {
            x0 = x0.min(q.0);
            y0 = y0.min(q.1);
            x1 = x1.max(q.0);
            y1 = y1.max(q.1);
        }
        let (w, h) = (x1 - x0, y1 - y0);
        if w <= 0.0 || h <= 0.0 || w > 14.0 || h > 14.0 || (w > 4.5 && h > 4.5) {
            return None;
        }
        rects.push((x0, y0, w, h));
    }
    let mediana = |mut v: Vec<f32>| -> f32 {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        v[v.len() / 2]
    };
    // Fila horizontal.
    if alto <= 4.5 && ancho >= 40.0 {
        let mut r = rects.clone();
        r.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        if r.iter().all(|q| (q.1 - r[0].1).abs() <= 0.6 && (q.3 - alto).abs() <= 0.6) {
            let huecos: Vec<f32> = r
                .windows(2)
                .map(|w| w[1].0 - (w[0].0 + w[0].2))
                .filter(|h| *h > 0.0)
                .collect();
            if huecos.len() >= 7 {
                return Some((
                    false,
                    mediana(r.iter().map(|q| q.2).collect()),
                    mediana(huecos),
                    alto,
                ));
            }
        }
    }
    // Columna vertical.
    if ancho <= 4.5 && alto >= 40.0 {
        let mut r = rects.clone();
        r.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        if r.iter().all(|q| (q.0 - r[0].0).abs() <= 0.6 && (q.2 - ancho).abs() <= 0.6) {
            let huecos: Vec<f32> = r
                .windows(2)
                .map(|w| w[1].1 - (w[0].1 + w[0].3))
                .filter(|h| *h > 0.0)
                .collect();
            if huecos.len() >= 7 {
                return Some((
                    false,
                    mediana(r.iter().map(|q| q.3).collect()),
                    mediana(huecos),
                    ancho,
                ));
            }
        }
    }
    // Perímetro de un recuadro.
    if ancho >= 40.0 && alto >= 40.0 {
        let mut lados = [0usize; 4];
        for q in &rects {
            let (cx, cy) = (q.0 + q.2 / 2.0, q.1 + q.3 / 2.0);
            if cy <= 4.5 {
                lados[0] += 1;
            } else if cy >= alto - 4.5 {
                lados[1] += 1;
            } else if cx <= 4.5 {
                lados[2] += 1;
            } else if cx >= ancho - 4.5 {
                lados[3] += 1;
            } else {
                return None;
            }
        }
        if lados.iter().filter(|n| **n >= 3).count() >= 3 {
            let trazo = mediana(rects.iter().map(|q| q.2.max(q.3)).collect());
            let grosor = mediana(rects.iter().map(|q| q.2.min(q.3)).collect());
            let mut arriba: Vec<(f32, f32, f32, f32)> = rects
                .iter()
                .copied()
                .filter(|q| q.1 + q.3 / 2.0 <= 4.5)
                .collect();
            arriba.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            let huecos: Vec<f32> = arriba
                .windows(2)
                .map(|w| w[1].0 - (w[0].0 + w[0].2))
                .filter(|h| *h > 0.0)
                .collect();
            let hueco = if huecos.is_empty() { trazo } else { mediana(huecos) };
            return Some((true, trazo, hueco, grosor));
        }
    }
    None
}

/// (v0.77, R84) Emite la punteada reconocida como forma preset
/// con trazo punteado verdadero (ver punteada_de_rectangulos).
#[allow(clippy::too_many_arguments)]
fn xml_forma_grafico_punteada(
    prst: &str,
    ext_ancho_pt: f32,
    ext_alto_pt: f32,
    grosor_pt: f32,
    color: (u8, u8, u8),
    punteado: (f32, f32),
    id_dibujo: u32,
    de_racimo: bool,
) -> String {
    let (trazo, hueco) = punteado;
    let dash = if trazo <= hueco && trazo <= 2.0 * grosor_pt.max(0.25) {
        "sysDot"
    } else if trazo >= 3.0 * hueco.max(0.1) {
        "lgDash"
    } else {
        "dash"
    };
    format!(
        r##"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvPr id="{id}" name="{nombre} {id}"/><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="{prst}"><a:avLst/></a:prstGeom><a:noFill/><a:ln w="{w}"><a:solidFill><a:srgbClr val="{color:02X}"/></a:solidFill><a:prstDash val="{dash}"/></a:ln></wps:spPr><wps:style><a:lnRef idx="0"><a:schemeClr val="tx1"/></a:lnRef><a:fillRef idx="0"><a:schemeClr val="accent1"/></a:fillRef><a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="tx1"/></a:fontRef></wps:style><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic>"##,
        id = id_dibujo,
        nombre = if de_racimo { "Racimo" } else { "Forma" },
        cx = emu(ext_ancho_pt.max(grosor_pt)).max(1),
        cy = emu(ext_alto_pt.max(grosor_pt)).max(1),
        w = emu(grosor_pt).max(1),
        color = ((color.0 as u32) << 16) | ((color.1 as u32) << 8) | color.2 as u32,
    )
}

fn xml_forma_grafico(
    forma: crate::pdf_entrada::FormaNativa,
    ext_ancho_pt: f32,
    ext_alto_pt: f32,
    caja_ancho_pt: f32,
    caja_alto_pt: f32,
    grosor_pt: f32,
    color_trazo: (u8, u8, u8),
    color_relleno: Option<(u8, u8, u8)>,
    con_trazo: bool,
    polilineas: &[Vec<(f32, f32)>],
    id_dibujo: u32,
    contenido: &str,
    de_racimo: bool,
    punteado: Option<(f32, f32)>,
) -> String {
    use crate::pdf_entrada::FormaNativa;
    // (v0.73) es_pastilla (R59/R61) y anillo (R62): ver abajo.
    let (cx, cy, flip, geom, es_pastilla, anillo) = match forma {
        FormaNativa::Linea => {
            // Dirección del segmento: primer y último punto de la
            // polilínea (y hacia abajo). La preset "line" va de la
            // esquina superior-izquierda a la inferior-derecha; el
            // flip la pone en el sentido del trazo original.
            let (dx, dy) = polilineas
                .first()
                .and_then(|p| {
                    let a = *p.first()?;
                    let b = *p.last()?;
                    Some((b.0 - a.0, b.1 - a.1))
                })
                .unwrap_or((caja_ancho_pt, caja_alto_pt));
            let mut flip = String::new();
            if dx < 0.0 {
                flip.push_str(" flipH=\"1\"");
            }
            if dy < 0.0 {
                flip.push_str(" flipV=\"1\"");
            }
            let (cx, cy) = extension_linea(
                ext_ancho_pt,
                ext_alto_pt,
                caja_ancho_pt,
                caja_alto_pt,
                grosor_pt,
            );
            (
                cx,
                cy,
                flip,
                "<a:prstGeom prst=\"line\"><a:avLst/></a:prstGeom>".to_string(),
                false,
                None,
            )
        }
        FormaNativa::Rectangulo | FormaNativa::Elipse => {
            let prst = if forma == FormaNativa::Rectangulo {
                "rect"
            } else {
                "ellipse"
            };
            // (v0.66, R46) Girada: ext = lados reales (escalados si
            // la extensión en línea venía capada) y rot en el xfrm.
            match rotacion_forma(forma, polilineas) {
                Some((lado_a, lado_b, grados)) => {
                    let escala = if caja_ancho_pt > 0.0 && caja_alto_pt > 0.0 {
                        (ext_ancho_pt / caja_ancho_pt)
                            .min(ext_alto_pt / caja_alto_pt)
                            .min(1.0)
                    } else {
                        1.0
                    };
                    (
                        emu(lado_a * escala).max(1),
                        emu(lado_b * escala).max(1),
                        format!(" rot=\"{}\"", (grados * 60000.0).round() as i64),
                        format!("<a:prstGeom prst=\"{prst}\"><a:avLst/></a:prstGeom>"),
                        false,
                        None,
                    )
                }
                None => {
                    // (v0.94, R145) Redondeado normal: el contorno
                    // trae su radio medido y sale roundRect con
                    // ese adj, no rect de esquinas vivas. El texto
                    // dentro no cambia de régimen (es_pastilla
                    // sigue false: wrap="none" es solo del rótulo
                    // de pastilla Libre, R61).
                    let geom = if forma == FormaNativa::Rectangulo {
                        match radio_redondeado(polilineas, caja_ancho_pt, caja_alto_pt) {
                            Some(r) => geom_pastilla(r, caja_ancho_pt, caja_alto_pt),
                            None => {
                                format!("<a:prstGeom prst=\"{prst}\"><a:avLst/></a:prstGeom>")
                            }
                        }
                    } else {
                        format!("<a:prstGeom prst=\"{prst}\"><a:avLst/></a:prstGeom>")
                    };
                    (
                        emu(ext_ancho_pt).max(1),
                        emu(ext_alto_pt).max(1),
                        String::new(),
                        geom,
                        false,
                        None,
                    )
                }
            }
        }
        FormaNativa::Triangulo => {
            // Esquinas exactas del trazado, normalizadas a 0..100000
            // de la caja original. Si no hay 3 esquinas (no debería
            // pasar: la clasificación lo garantiza), el preset.
            let mut pts: Vec<(f32, f32)> = polilineas
                .first()
                .map(|p| {
                    let mut v = p.clone();
                    if v.len() > 1
                        && (v[0].0 - v[v.len() - 1].0).abs() <= 0.05
                        && (v[0].1 - v[v.len() - 1].1).abs() <= 0.05
                    {
                        v.pop();
                    }
                    v.dedup_by(|a, b| {
                        ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt() <= 0.01
                    });
                    v
                })
                .unwrap_or_default();
            pts.truncate(3);
            let geom = if pts.len() == 3 && caja_ancho_pt > 0.0 && caja_alto_pt > 0.0 {
                let mut camino = String::new();
                for (i, (x, y)) in pts.iter().enumerate() {
                    let nx = ((x / caja_ancho_pt) * 100000.0)
                        .round()
                        .clamp(0.0, 100000.0) as i64;
                    let ny = ((y / caja_alto_pt) * 100000.0)
                        .round()
                        .clamp(0.0, 100000.0) as i64;
                    if i == 0 {
                        camino.push_str(&format!(
                            "<a:moveTo><a:pt x=\"{nx}\" y=\"{ny}\"/></a:moveTo>"
                        ));
                    } else {
                        camino.push_str(&format!(
                            "<a:lnTo><a:pt x=\"{nx}\" y=\"{ny}\"/></a:lnTo>"
                        ));
                    }
                }
                format!(
                    "<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l=\"l\" t=\"t\" r=\"r\" b=\"b\"/><a:pathLst><a:path w=\"100000\" h=\"100000\">{camino}<a:close/></a:path></a:pathLst></a:custGeom>"
                )
            } else {
                "<a:prstGeom prst=\"triangle\"><a:avLst/></a:prstGeom>".to_string()
            };
            (
                emu(ext_ancho_pt).max(1),
                emu(ext_alto_pt).max(1),
                String::new(),
                geom,
                false,
                None,
            )
        }
        // (v0.66, R44) Forma libre: custGeom con un a:path por
        // subcamino, puntos normalizados a 0..100000 de la caja
        // original. Subcamino cerrado: close y relleno normal;
        // abierto (conector): fill="none" para que Word no lo
        // cierre rellenándolo. La caja puede tener un lado nulo
        // (polilínea vertical/horizontal): se normaliza contra
        // 0,01 pt y la extensión lleva al menos el grosor.
        FormaNativa::Libre => {
            let ancho = caja_ancho_pt.max(0.01);
            let alto = caja_alto_pt.max(0.01);
            // (v0.77, R84) Punteada de rectángulos pequeños sin
            // trazo propio: línea o rect con prstDash verdadero.
            if !con_trazo && color_relleno.is_some() && contenido.is_empty() {
                if let Some((es_rect, trazo, hueco, grosor)) =
                    punteada_de_rectangulos(polilineas, ancho, alto)
                {
                    let prst = if es_rect { "rect" } else { "line" };
                    return xml_forma_grafico_punteada(
                        prst,
                        ext_ancho_pt,
                        ext_alto_pt,
                        grosor,
                        color_relleno.unwrap(),
                        (trazo, hueco),
                        id_dibujo,
                        de_racimo,
                    );
                }
            }
            // (v0.73, R59) Pastilla: un solo contorno cerrado que
            // es un rectángulo redondeado sale como 4 lados + 4
            // arcos, no como polígono de cientos de puntos.
            let pastilla = radio_redondeado(polilineas, ancho, alto);
            // (v0.73, R62) Anillo: borde grueso como relleno entre
            // dos contornos → un contorno con trazo (ver
            // contorno_anillo). Solo con relleno y sin trazo: si
            // ya hay trazo, los dos contornos son dibujo propio.
            let anillo = if pastilla.is_none() && color_relleno.is_some() && !con_trazo {
                contorno_anillo(polilineas)
            } else {
                None
            };
            if let Some(r) = pastilla {
                (
                    emu(ext_ancho_pt.max(grosor_pt)).max(1),
                    emu(ext_alto_pt.max(grosor_pt)).max(1),
                    String::new(),
                    geom_pastilla(r, ancho, alto),
                    true,
                    None,
                )
            } else if anillo.is_none()
                && polilineas.len() == 1
                && preset_contorno(
                    &{
                        let mut v = polilineas[0].clone();
                        if v.len() > 2
                            && (v[0].0 - v[v.len() - 1].0).abs() <= 0.05
                            && (v[0].1 - v[v.len() - 1].1).abs() <= 0.05
                        {
                            v.pop();
                        }
                        v
                    },
                    ancho,
                    alto,
                )
                .is_some()
            {
                // (v0.74, R69) Rombo/triángulo predefinido: misma
                // silueta, forma editable de Word.
                let mut v = polilineas[0].clone();
                if v.len() > 2
                    && (v[0].0 - v[v.len() - 1].0).abs() <= 0.05
                    && (v[0].1 - v[v.len() - 1].1).abs() <= 0.05
                {
                    v.pop();
                }
                (
                    emu(ext_ancho_pt.max(grosor_pt)).max(1),
                    emu(ext_alto_pt.max(grosor_pt)).max(1),
                    String::new(),
                    preset_contorno(&v, ancho, alto).unwrap(),
                    false,
                    None,
                )
            } else {
            let fuente: Vec<Vec<(f32, f32)>> = match &anillo {
                Some((pts, _)) => vec![pts.clone()],
                None => polilineas.to_vec(),
            };
            let mut caminos = String::new();
            for p in &fuente {
                let mut pts: Vec<(f32, f32)> = p.clone();
                pts.dedup_by(|a, b| {
                    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt() <= 0.01
                });
                if pts.len() < 2 {
                    continue;
                }
                let cerrado = ((pts[0].0 - pts[pts.len() - 1].0).powi(2)
                    + (pts[0].1 - pts[pts.len() - 1].1).powi(2))
                .sqrt()
                    <= 0.05;
                if cerrado && pts.len() > 2 {
                    pts.pop();
                }
                let mut camino = String::new();
                for (i, (x, y)) in pts.iter().enumerate() {
                    let nx = ((x / ancho) * 100000.0).round().clamp(0.0, 100000.0) as i64;
                    let ny = ((y / alto) * 100000.0).round().clamp(0.0, 100000.0) as i64;
                    if i == 0 {
                        camino.push_str(&format!(
                            "<a:moveTo><a:pt x=\"{nx}\" y=\"{ny}\"/></a:moveTo>"
                        ));
                    } else {
                        camino.push_str(&format!(
                            "<a:lnTo><a:pt x=\"{nx}\" y=\"{ny}\"/></a:lnTo>"
                        ));
                    }
                }
                if cerrado {
                    caminos.push_str(&format!(
                        "<a:path w=\"100000\" h=\"100000\">{camino}<a:close/></a:path>"
                    ));
                } else {
                    caminos.push_str(&format!(
                        "<a:path w=\"100000\" h=\"100000\" fill=\"none\">{camino}</a:path>"
                    ));
                }
            }
            // (v0.73, R60) Rectángulo de texto con guías válidas
            // (l/t/r/b = lados de la forma): qué pasa — salía
            // l="0" t="0" r="100000" b="100000", que no son guías
            // del custGeom; por qué importa — Word puede ignorar
            // un rectángulo de texto inválido y calcular el área
            // de texto de la forma a su manera (recortando por
            // las esquinas o partiendo el nombre).
            let geom = format!(
                "<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l=\"l\" t=\"t\" r=\"r\" b=\"b\"/><a:pathLst>{caminos}</a:pathLst></a:custGeom>"
            );
            (
                emu(ext_ancho_pt.max(grosor_pt)).max(1),
                emu(ext_alto_pt.max(grosor_pt)).max(1),
                String::new(),
                geom,
                false,
                anillo.map(|(_, g)| (color_relleno.unwrap_or(color_trazo), g)),
            )
            }
        }
    };
    // (v0.73, R62) Anillo: sin relleno y con trazo del color que
    // era relleno, de grosor el margen entre contornos.
    let (color_relleno, con_trazo, color_trazo, grosor_pt) = match anillo {
        Some((color, grosor)) => (None, true, color, grosor),
        None => (color_relleno, con_trazo, color_trazo, grosor_pt),
    };
    let relleno = match color_relleno {
        Some((r, g, b)) => format!(
            "<a:solidFill><a:srgbClr val=\"{:02X}{:02X}{:02X}\"/></a:solidFill>",
            r, g, b
        ),
        None => "<a:noFill/>".to_string(),
    };
    let (tr, tg, tb) = color_trazo;
    // (v0.76, R78) Punteado verdadero: el patrón del operador
    // d del PDF sale como a:prstDash (dash si el trazo es largo,
    // sysDot si es punto: trazo <= hueco y <= 2x el grosor).
    let dash_xml = match punteado {
        Some((trazo, hueco)) if con_trazo => {
            let val = if trazo <= hueco && trazo <= 2.0 * grosor_pt.max(0.25) {
                "sysDot"
            } else if trazo >= 3.0 * hueco.max(0.1) {
                "lgDash"
            } else {
                "dash"
            };
            format!("<a:prstDash val=\"{val}\"/>")
        }
        _ => String::new(),
    };
    let linea = if con_trazo {
        format!(
            "<a:ln w=\"{}\"><a:solidFill><a:srgbClr val=\"{:02X}{:02X}{:02X}\"/></a:solidFill>{dash_xml}</a:ln>",
            emu(grosor_pt).max(1),
            tr,
            tg,
            tb
        )
    } else {
        "<a:ln><a:noFill/></a:ln>".to_string()
    };
    // (v0.60, R12) Texto dentro de la forma: con contenido, la
    // forma es un cuadro de texto (txBox="1") y lleva el wps:txbx
    // tras el bodyPr; sin contenido, como antes.
    // (v0.61, R14e) Autofit: cuando la forma lleva texto, el cuerpo
    // crece para que el texto quepa (`spAutoFit`); sin él, una
    // fuente sustituta algo más ancha envuelve el texto a una línea
    // extra y Word lo recorta por el borde inferior de la forma
    // (el panel NUEVO de oficio-2). Sin texto, el bodyPr queda
    // vacío como antes.
    let (cnv_sp_pr, txbx, body_pr) = if contenido.is_empty() {
        (
            "<wps:cNvSpPr/>".to_string(),
            String::new(),
            "<wps:bodyPr/>".to_string(),
        )
    } else if forma == FormaNativa::Libre && es_pastilla {
        // (v0.73, R61) Nombre dentro de una pastilla: qué pasa —
        // un nombre largo que en el PDF cabe en un renglón se
        // partía en dos dentro de la caja baja y quedaba
        // recortado; por qué — el área de texto útil se estrecha
        // (márgenes internos + esquinas redondeadas) y Word
        // envuelve el texto. El rótulo de una pastilla es de un
        // renglón por construcción (R58 exige que quepa), así que
        // wrap="none" y sin márgenes internos: no se parte.
        (
            "<wps:cNvSpPr txBox=\"1\"/>".to_string(),
            format!("<wps:txbx><w:txbxContent>{contenido}</w:txbxContent></wps:txbx>"),
            "<wps:bodyPr wrap=\"none\" anchor=\"ctr\" lIns=\"0\" rIns=\"0\" tIns=\"0\" bIns=\"0\"/>"
                .to_string(),
        )
    } else if forma == FormaNativa::Libre {
        // (v0.72, R58) Caja de diagrama con su nombre dentro: el
        // texto va centrado vertical en la caja (anchor="ctr") con
        // márgenes internos mínimos, sin spAutoFit: la caja tiene
        // su tamaño medido y no debe crecer ni desplazar el nombre
        // a su borde superior.
        (
            "<wps:cNvSpPr txBox=\"1\"/>".to_string(),
            format!("<wps:txbx><w:txbxContent>{contenido}</w:txbxContent></wps:txbx>"),
            "<wps:bodyPr anchor=\"ctr\" lIns=\"18288\" rIns=\"18288\" tIns=\"0\" bIns=\"0\"/>"
                .to_string(),
        )
    } else if {
        // (v0.84, R115) Forma preset con holgura vertical clara:
        // qué pasa — una elipse alta con una línea de texto se
        // encogía a la altura del texto y lo pegaba arriba;
        // por qué — `spAutoFit` manda sobre el extent medido del
        // PDF. Con holgura (alto ≥2,5× el texto estimado y ≥18 pt
        // libres) la caja conserva su tamaño y centra el texto,
        // como las cajas Libre de R58. Sin holgura se queda
        // spAutoFit (panel que el texto casi llena, R14e).
        let lineas = (contenido.matches("<w:p>").count()
            + contenido.matches("<w:p ").count())
        .max(1) as f32;
        let tam_max = contenido
            .split("w:sz w:val=\"")
            .skip(1)
            .filter_map(|r| r.split('"').next()?.parse::<f32>().ok())
            .fold(0.0f32, f32::max)
            / 2.0;
        let alto_texto = lineas * tam_max.max(1.0) * 1.15;
        ext_alto_pt >= 2.5 * alto_texto && ext_alto_pt - alto_texto >= 18.0
    } {
        (
            "<wps:cNvSpPr txBox=\"1\"/>".to_string(),
            format!("<wps:txbx><w:txbxContent>{contenido}</w:txbxContent></wps:txbx>"),
            "<wps:bodyPr anchor=\"ctr\" lIns=\"18288\" rIns=\"18288\" tIns=\"0\" bIns=\"0\"/>"
                .to_string(),
        )
    } else {
        (
            "<wps:cNvSpPr txBox=\"1\"/>".to_string(),
            format!("<wps:txbx><w:txbxContent>{contenido}</w:txbxContent></wps:txbx>"),
            "<wps:bodyPr><a:spAutoFit/></wps:bodyPr>".to_string(),
        )
    };
    format!(
        r##"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvPr id="{id}" name="{nombre} {id}"/>{cnv_sp_pr}<wps:spPr><a:xfrm{flip}><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>{geom}{relleno}{linea}</wps:spPr><wps:style><a:lnRef idx="0"><a:schemeClr val="tx1"/></a:lnRef><a:fillRef idx="0"><a:schemeClr val="accent1"/></a:fillRef><a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="tx1"/></a:fontRef></wps:style>{txbx}{body_pr}</wps:wsp></a:graphicData></a:graphic>"##,
        id = id_dibujo,
        nombre = if de_racimo { "Racimo" } else { "Forma" },
        cx = cx,
        cy = cy,
        flip = flip,
        geom = geom,
        relleno = relleno,
        linea = linea,
        cnv_sp_pr = cnv_sp_pr,
        body_pr = body_pr,
        txbx = txbx
    )
}

/// Forma nativa anclada DELANTE del texto (v0.10), en su posición
/// absoluta de la página: igual que xml_dibujo_anclado_cuerpo pero
/// con un WordProcessingShape en vez de una imagen.
#[allow(clippy::too_many_arguments)]
/// Forma nativa anclada a la página (v0.10): wp:anchor con
/// posición absoluta (x_pt/y_pt desde la esquina superior-izquierda
/// de la página). `detras` (v0.35) escribe behindDoc=1 (la banda de
/// página va detrás del texto que se le monta encima); en
/// diapositivas y demás formas es false (delante). Una forma que
/// rebasa por arriba (y_pt negativo, p. ej. una banda a sangre) se
/// recorta a y=0 encogiendo su alto para que el borde inferior quede
/// en su sitio (un posOffset negativo no es fiable en todos los
/// lectores). `ancla_parrafo` (v0.43, Trabajador B): true = el ancla
/// es relativa al párrafo portador (positionH relativeFrom="margin",
/// positionV relativeFrom="paragraph") y x_pt/y_pt son
/// desplazamientos desde ese párrafo, no coordenadas de página; el
/// recorte a y=0 no se aplica (el desplazamiento es >= 0 por
/// construcción). false = ancla absoluta de página (lo de siempre).
#[allow(clippy::too_many_arguments)]
fn xml_forma_anclada(
    forma: crate::pdf_entrada::FormaNativa,
    x_pt: f32,
    y_pt: f32,
    ancho_pt: f32,
    alto_pt: f32,
    grosor_pt: f32,
    color_trazo: (u8, u8, u8),
    color_relleno: Option<(u8, u8, u8)>,
    con_trazo: bool,
    detras: bool,
    ancla_parrafo: bool,
    polilineas: &[Vec<(f32, f32)>],
    id_dibujo: u32,
    contenido: &str,
    de_racimo: bool,
    punteado: Option<(f32, f32)>,
) -> String {
    let (y_pt, alto_pt) = if y_pt < 0.0 && !ancla_parrafo {
        (0.0, (alto_pt + y_pt).max(1.0))
    } else {
        (y_pt, alto_pt)
    };
    // (v0.66, R46) Forma girada: la extensión es la de los lados
    // reales y el offset se corre para conservar el centro de la
    // caja envolvente (Word gira sobre el centro de la forma).
    let (x_pt, y_pt, cx, cy) = match rotacion_forma(forma, polilineas) {
        Some((lado_a, lado_b, _)) => (
            x_pt + (ancho_pt - lado_a) / 2.0,
            y_pt + (alto_pt - lado_b) / 2.0,
            emu(lado_a).max(1),
            emu(lado_b).max(1),
        ),
        None => {
            let (cx, cy) = match forma {
                crate::pdf_entrada::FormaNativa::Linea => {
                    extension_linea(ancho_pt, alto_pt, ancho_pt, alto_pt, grosor_pt)
                }
                _ => (emu(ancho_pt).max(1), emu(alto_pt).max(1)),
            };
            (x_pt, y_pt, cx, cy)
        }
    };
    let ox = emu(x_pt);
    let oy = emu(y_pt);
    let grafico = xml_forma_grafico(
        forma,
        ancho_pt,
        alto_pt,
        ancho_pt,
        alto_pt,
        grosor_pt,
        color_trazo,
        color_relleno,
        con_trazo,
        polilineas,
        id_dibujo,
        contenido,
        de_racimo,
        punteado,
    );
    let detras_xml = if detras { "1" } else { "0" };
    // (v0.46, WF) REGLA 4: un rectángulo de color detrás del texto
    // (tarjeta o banda de página) es el fondo del texto: sale con
    // relativeHeight por encima de las imágenes de fondo. La caja
    // gris de la portada quedaba tapada por el grabado — una imagen
    // anclada detrás del texto con relativeHeight 0 — y con el
    // mismo valor los dos motores ordenan por documento (y en
    // sentido opuesto); el relativeHeight explícito es el orden z
    // que ambos respetan (verificado en LibreOffice con dos
    // rectángulos solapados: relativeHeight 5 pinta encima aunque
    // vaya después en el documento).
    // (v0.76, R75) Capas crecientes: qué pasa — 270 de 273 objetos
    // del árbol salían con relativeHeight="0" y el orden z quedaba
    // a criterio de cada lector; por qué importa — una cápsula
    // vacía emitida después puede tapar el nombre de la anterior.
    // El id de dibujo crece en orden de emisión (orden de dibujo
    // reconstruido), así que es la capa: lo emitido después pinta
    // encima, como en el PDF. behindDoc sigue separando fondos.
    let rel_height = id_dibujo;
    let (rel_h, rel_v) = if ancla_parrafo {
        ("margin", "paragraph")
    } else {
        ("page", "page")
    };
    format!(
        r#"<w:drawing><wp:anchor xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="{rel_height}" behindDoc="{detras_xml}" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="{rel_h}"><wp:posOffset>{ox}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="{rel_v}"><wp:posOffset>{oy}</wp:posOffset></wp:positionV><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapNone/><wp:docPr id="{id}" name="{nombre} {id}"/><wp:cNvGraphicFramePr/>{grafico}</wp:anchor></w:drawing>"#,
        ox = ox,
        oy = oy,
        cx = cx,
        cy = cy,
        id = id_dibujo,
        nombre = if de_racimo { "Racimo" } else { "Forma" },
        grafico = grafico
    )
}

/// Forma nativa en línea (v0.10): wp:inline con el
/// WordProcessingShape. `ancho_pt`/`alto_pt` son la extensión en el
/// .docx (capada al ancho útil); `caja_ancho_pt`/`caja_alto_pt` son
/// la caja original del trazado (normalización del triángulo).
#[allow(clippy::too_many_arguments)]
/// Sangría izquierda (twips) para un bloque en línea cuya x del PDF
/// es `x_pt` (v0.59, R7): reproduce la posición horizontal del PDF
/// dentro del área de texto. Topada para que sangría + ancho quepa
/// en el ancho útil: la forma siempre queda visible, nunca recortada
/// por el margen derecho.
fn sangria_en_linea(x_pt: f32, ancho_pt: f32, margen_izq_pt: f32, ancho_util_pt: f32) -> i32 {
    let sangria = (x_pt - margen_izq_pt).max(0.0);
    let tope = (ancho_util_pt - ancho_pt).max(0.0);
    (sangria.min(tope) * 20.0).round() as i32
}

/// pPr de un párrafo con un bloque en línea (forma o cuadro de
/// texto, v0.59 R7): espaciado de cuerpo, antes medido, sangría
/// izquierda medida. Sin salto ni paso de cuerpo no hay pPr (como
/// antes).
fn ppr_bloque_en_linea(
    ctx: &Ctx,
    salto_pendiente: bool,
    espacio_antes_pt: f32,
    sangria_twips: i32,
    alto_pt: f32,
) -> String {
    if ctx.paso_cuerpo > 0.0 {
        // (v0.86, R127) El portador de un bloque en línea paga
        // exactamente el alto del bloque: con caja auto de cuerpo
        // una regla fina de 1 pt pagaba ~15 pt de caja (artículo:
        // título de sección + regla + cuerpo pagaban el hueco tres
        // veces, dy +31 pt por título). Qué pasa: el párrafo
        // portador no lleva texto, su caja no es un renglón de
        // cuerpo; por qué: el alto en el flujo es el del objeto.
        // Guarda medida: exacto solo en paneles altos
        // (>=90 pt, artículo dy 50,8->47,5); en bloques bajos/
        // medios la caja auto ya pagaba parte del hueco medido
        // y el exacto movía la cascada (demo 230->216).
        let (linea, regla) = if alto_pt >= 90.0 {
            ((alto_pt.max(1.0) * 20.0).round() as i32, "exact")
        } else {
            (((ctx.paso_cuerpo / 1.2) * 240.0).round() as i32, "auto")
        };
        // (v0.55, R2b) El dibujo o la forma en línea no lleva
        // después plano: el hueco a lo que sigue lo lleva el antes
        // medido del párrafo siguiente (ver
        // `espaciado_alrededor_imagenes`).
        let despues = 0;
        // (v0.58) Espacio antes medido (como Imagen).
        let antes_xml = if espacio_antes_pt > 0.0 {
            format!(
                " w:before=\"{}\"",
                (espacio_antes_pt * 20.0).round() as i32
            )
        } else {
            String::new()
        };
        PPr::new()
            .con_si(
                salto_pendiente,
                "w:pageBreakBefore",
                "<w:pageBreakBefore/>",
            )
            .con(
                "w:spacing",
                format!(
                    "<w:spacing w:after=\"{}\"{} w:line=\"{}\" w:lineRule=\"{}\"/>",
                    despues, antes_xml, linea, regla
                ),
            )
            .con_si(
                sangria_twips > 0,
                "w:ind",
                format!("<w:ind w:left=\"{}\"/>", sangria_twips),
            )
            .a_xml()
    } else if salto_pendiente || espacio_antes_pt > 0.0 || sangria_twips > 0 {
        // (v0.94, R147) Sin paso de cuerpo medido (documento con
        // poco texto) el antes medido y la sangría se tiraban:
        // la forma en línea salía pegada al bloque anterior y el
        // hueco se compensaba en el antes del párrafo siguiente.
        // Como Imagen/FilaImagenes, el antes se escribe igual.
        PPr::new()
            .con_si(
                salto_pendiente,
                "w:pageBreakBefore",
                "<w:pageBreakBefore/>",
            )
            .con_si(
                espacio_antes_pt > 0.0,
                "w:spacing",
                format!(
                    "<w:spacing w:after=\"0\" w:before=\"{}\"/>",
                    (espacio_antes_pt * 20.0).round() as i32
                ),
            )
            .con_si(
                sangria_twips > 0,
                "w:ind",
                format!("<w:ind w:left=\"{}\"/>", sangria_twips),
            )
            .a_xml()
    } else {
        String::new()
    }
}

fn xml_forma_en_linea(
    forma: crate::pdf_entrada::FormaNativa,
    ancho_pt: f32,
    alto_pt: f32,
    caja_ancho_pt: f32,
    caja_alto_pt: f32,
    grosor_pt: f32,
    color_trazo: (u8, u8, u8),
    color_relleno: Option<(u8, u8, u8)>,
    con_trazo: bool,
    polilineas: &[Vec<(f32, f32)>],
    id_dibujo: u32,
    contenido: &str,
    de_racimo: bool,
    punteado: Option<(f32, f32)>,
) -> String {
    // Misma regla que en el ancla: para una línea, el lado nulo de
    // la extensión va con el grosor (ver extension_linea).
    let (cx, cy) = match rotacion_forma(forma, polilineas) {
        // (v0.66, R46) Girada en línea: extensión de los lados
        // reales, escalada como en xml_forma_grafico.
        Some((lado_a, lado_b, _)) => {
            let escala = if caja_ancho_pt > 0.0 && caja_alto_pt > 0.0 {
                (ancho_pt / caja_ancho_pt)
                    .min(alto_pt / caja_alto_pt)
                    .min(1.0)
            } else {
                1.0
            };
            (
                emu(lado_a * escala).max(1),
                emu(lado_b * escala).max(1),
            )
        }
        None => match forma {
            crate::pdf_entrada::FormaNativa::Linea => extension_linea(
                ancho_pt,
                alto_pt,
                caja_ancho_pt,
                caja_alto_pt,
                grosor_pt,
            ),
            _ => (emu(ancho_pt).max(1), emu(alto_pt).max(1)),
        },
    };
    let grafico = xml_forma_grafico(
        forma,
        ancho_pt,
        alto_pt,
        caja_ancho_pt,
        caja_alto_pt,
        grosor_pt,
        color_trazo,
        color_relleno,
        con_trazo,
        polilineas,
        id_dibujo,
        contenido,
        de_racimo,
        punteado,
    );
    format!(
        r#"<w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="{id}" name="{nombre} {id}"/><wp:cNvGraphicFramePr/>{grafico}</wp:inline></w:drawing>"#,
        cx = cx,
        cy = cy,
        id = id_dibujo,
        nombre = if de_racimo { "Racimo" } else { "Forma" },
        grafico = grafico
    )
}

/// Una corrida de texto a XML de Word. `idioma_doc` es el idioma del
/// documento: una corrida con otro idioma lleva w:lang propio (v0.17,
/// Paquete D, /Lang por fragmento).
/// Una corrida de texto (un <w:r> con su <w:rPr>).
/// `tamano_estilo_pt` es el tamaño del estilo del párrafo que la
/// contiene (Normal = cuerpo medido; Heading 1/2/3 = 18/14/13 pt):
/// en modo limpio (v0.43) la corrida omite su w:sz cuando está a
/// ±0.5 pt de ese tamaño (lo hereda del estilo) y omite su w:rFonts
/// cuando es la fuente principal del documento.
fn xml_corrida(c: &Corrida, idioma_doc: &str, ctx: &Ctx, tamano_estilo_pt: f32) -> String {
    let mut s = String::new();
    if !c.texto.is_empty() {
        s.push_str("<w:r><w:rPr>");
        // (v0.43, punto 10) Orden de los hijos de w:rPr según el
        // esquema OOXML (CT_RPr): rFonts < b < i < strike < color <
        // sz < highlight < u < vertAlign < lang. En v0.42 salían en
        // el orden en que se calculaban (lang primero, u antes de
        // strike, vertAlign antes de highlight/color/sz) y el archivo
        // no era válido según el esquema.
        // Fuente original del PDF: sin esto Word cae a Calibri y el
        // texto refluye distinto (Calibri mide distinto que Montserrat).
        // En modo limpio se omite cuando es la fuente principal: el
        // estilo ya la declara y la corrida la hereda.
        if !c.fuente.is_empty() && !(ctx.limpio && c.fuente == ctx.fuente_principal) {
            let f = esc(&c.fuente);
            s.push_str(&format!(
                "<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:cs=\"{f}\"/>",
                f = f
            ));
        }
        if c.negrita {
            s.push_str("<w:b/>");
        }
        if c.cursiva {
            s.push_str("<w:i/>");
        }
        if c.tachado {
            s.push_str("<w:strike/>");
        }
        if let Some((r, g, b)) = c.color {
            s.push_str(&format!("<w:color w:val=\"{:02X}{:02X}{:02X}\"/>", r, g, b));
        }
        // (v0.77, R83) Espaciado entre letras medido: w:spacing en
        // vigésimas de punto, en su sitio de CT_RPr (tras color,
        // antes de sz).
        if c.espaciado_letra_pt > 0.05 && !ctx.limpio {
            s.push_str(&format!(
                "<w:spacing w:val=\"{}\"/>",
                (c.espaciado_letra_pt * 20.0).round() as i32
            ));
        }
        // Tamaño de la corrida, en medios puntos. En modo limpio se
        // omite cuando está a ±0.5 pt del tamaño del estilo del
        // párrafo: la corrida hereda ese tamaño y el usuario puede
        // cambiarlo una vez en el estilo.
        if !(ctx.limpio && (c.tamano - tamano_estilo_pt).abs() <= 0.5) {
            s.push_str(&format!(
                "<w:sz w:val=\"{}\"/><w:szCs w:val=\"{}\"/>",
                medios_puntos(c.tamano),
                medios_puntos(c.tamano)
            ));
        }
        // Resaltado de una anotación /Highlight del PDF (v0.11).
        if let Some(h) = &c.resaltado {
            s.push_str(&format!("<w:highlight w:val=\"{}\"/>", h));
        }
        if c.subrayado {
            s.push_str("<w:u w:val=\"single\"/>");
        }
        // Superíndice/subíndice (v0.11): del Ts o del desplazamiento
        // de la línea base en el PDF.
        match c.vert_align {
            VertAlign::Super => s.push_str("<w:vertAlign w:val=\"superscript\"/>"),
            VertAlign::Sub => s.push_str("<w:vertAlign w:val=\"subscript\"/>"),
            VertAlign::Ninguno => {}
        }
        // (v0.90, R139) Corrida RTL pura (árabe/hebreo ya en orden
        // lógico): w:rtl en su sitio de CT_RPr (tras vertAlign,
        // antes de lang). Sin la marca, Word trata la corrida como
        // LTR y los neutros de los bordes (puntuación, números)
        // pueden caer al lado equivocado.
        if direccion_fragmento(&c.texto) == DireccionTexto::Rtl {
            s.push_str("<w:rtl/>");
        }
        // Idioma propio (v0.17): solo cuando difiere del documento.
        // Va al final: en CT_RPr, lang es el último hijo habitual.
        if let Some(lang) = &c.lang {
            if lang != idioma_doc {
                s.push_str(&format!("<w:lang w:val=\"{}\"/>", esc(lang)));
            }
        }
        s.push_str("</w:rPr>");
        s.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", esc_texto_corrida(&c.texto, &c.fuente)));
        s.push_str("</w:r>");
    }
    if let Some(id) = c.nota_pie {
        s.push_str(&format!(
            r#"<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="{}"/></w:r>"#,
            id
        ));
    }
    s
}

/// Corridas de un párrafo, agrupando las que comparten enlace en un
/// XML de los marcadores internos (v0.15, Paquete C): un par
/// <w:bookmarkStart>/<w:bookmarkEnd> vacío por marcador, válido como
/// hijo directo de <w:p> (apunta al inicio del párrafo que lo porta).
fn xml_marcadores(marcadores: &[(u32, String)]) -> String {
    let mut s = String::new();
    for (id, nombre) in marcadores {
        s.push_str(&format!(
            r#"<w:bookmarkStart w:id="{}" w:name="{}"/><w:bookmarkEnd w:id="{}"/>"#,
            id,
            esc(nombre),
            id
        ));
    }
    s
}

/// Vacía la lista de marcadores pendientes y devuelve su XML (v0.15).
fn tomar_marcadores(pendientes: &mut Vec<(u32, String)>) -> String {
    let xml = xml_marcadores(pendientes);
    pendientes.clear();
    xml
}

/// mismo <w:hyperlink> y envolviendo los valores de formulario en un
/// control de contenido (w:sdt, v0.15, Paquete C).
fn xml_corridas_parrafo(corridas: &[Corrida], ctx: &Ctx, tamano_estilo_pt: f32) -> String {
    let mut s = String::new();
    let mut i = 0;
    while i < corridas.len() {
        // Valor de un campo AcroForm: control de contenido en línea
        // con el nombre del campo como etiqueta (w:tag), para que en
        // Word se edite como campo de formulario y no como texto
        // suelto. Agrupa las corridas seguidas del mismo campo.
        if let Some(nombre) = corridas[i].campo_formulario.clone() {
            let id = ctx.id_sdt.get();
            ctx.id_sdt.set(id + 1);
            s.push_str(&format!(
                "<w:sdt><w:sdtPr><w:id w:val=\"{}\"/><w:tag w:val=\"{}\"/></w:sdtPr><w:sdtContent>",
                id,
                esc(&nombre)
            ));
            while i < corridas.len()
                && corridas[i].campo_formulario.as_deref() == Some(nombre.as_str())
            {
                s.push_str(&xml_corrida(&corridas[i], &ctx.idioma, ctx, tamano_estilo_pt));
                i += 1;
            }
            s.push_str("</w:sdtContent></w:sdt>");
            continue;
        }
        // Enlace interno (/GoTo, v0.15, Paquete C): las corridas
        // seguidas con el mismo marcador van en un <w:hyperlink
        // w:anchor="dest_N"> (sin r:id: el destino está en el documento).
        if let Some(marcador) = corridas[i].enlace_interno.clone() {
            s.push_str(&format!(
                r#"<w:hyperlink w:anchor="{}" w:history="1">"#,
                esc(&marcador)
            ));
            while i < corridas.len()
                && corridas[i].enlace_interno.as_deref() == Some(marcador.as_str())
            {
                s.push_str(&xml_corrida(&corridas[i], &ctx.idioma, ctx, tamano_estilo_pt));
                i += 1;
            }
            s.push_str("</w:hyperlink>");
            continue;
        }
        match &corridas[i].enlace {
            Some(uri) => {
                let rid = ctx.rel_enlaces.get(uri).cloned().unwrap_or_default();
                s.push_str(&format!(
                    r#"<w:hyperlink r:id="{}" w:history="1">"#,
                    rid
                ));
                while i < corridas.len() && corridas[i].enlace.as_deref() == Some(uri.as_str()) {
                    s.push_str(&xml_corrida(&corridas[i], &ctx.idioma, ctx, tamano_estilo_pt));
                    i += 1;
                }
                s.push_str("</w:hyperlink>");
            }
            None => {
                s.push_str(&xml_corrida(&corridas[i], &ctx.idioma, ctx, tamano_estilo_pt));
                i += 1;
            }
        }
    }
    s
}

/// Un párrafo con sus corridas y un estilo opcional.
/// Gráfico DrawingML de un cuadro de texto (v0.11): un
/// WordProcessingShape rectángulo con w:txbxContent dentro, con su
/// borde y su relleno. Lleva wps:bodyPr (Word lo exige: sin él
/// rechaza el archivo, como pasó con las formas de la v0.10) con
/// márgenes internos cero (v0.77, R81): la caja del cuadro ya es
/// la medida del texto en el PDF; los insets por defecto de Word
/// (7,2/3,6 pt) desplazaban el rótulo y en cuadros estrechos lo
/// partían o lo hacían desaparecer.
/// ¿Es este cuadro negro un fondo mal leído? (v0.61, R14) true si
/// lleva texto oscuro no vacío y ningún renglón claro: el negro es
/// el color por defecto del PDF (el intérprete lo registra cuando el
/// color de relleno no se fijó) y con texto oscuro el fondo negro es
/// invisible. Un renglón claro (texto blanco sobre panel negro real)
/// o una caja vacía (elemento de diseño) devuelven false.
fn cuadro_negro_es_fondo_mal_leido(parrafos: &[ParrafoTexto]) -> bool {
    let mut hay_texto_oscuro = false;
    for par in parrafos {
        for c in &par.corridas {
            if c.texto.trim().is_empty() {
                continue;
            }
            match c.color {
                Some((r, g, b)) => {
                    let luminancia =
                        (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.0;
                    if luminancia > 0.5 {
                        return false;
                    }
                    hay_texto_oscuro = true;
                }
                None => hay_texto_oscuro = true,
            }
        }
    }
    hay_texto_oscuro
}

fn xml_cuadro_texto_grafico(
    parrafos: &[ParrafoTexto],
    ancho_pt: f32,
    alto_pt: f32,
    borde: Option<((u8, u8, u8), f32)>,
    relleno: Option<(u8, u8, u8)>,
    // (v0.94, R145) Radio de esquina medido (0 = rect).
    radio_pt: f32,
    // (v0.71, R56) Giro horario del cuadro (0 = horizontal).
    rotacion_grados: f32,
    id_dibujo: u32,
    ctx: &Ctx,
) -> String {
    let cx = emu(ancho_pt).max(1);
    let cy = emu(alto_pt).max(1);
    // (v0.61, R14) Relleno negro con texto oscuro: el negro (0,0,0)
    // es el color por defecto del PDF y el intérprete lo registra
    // cuando el color de relleno no se fijó (los paneles
    // verde/melocotón de OmniDocBench salen negros y tapan su texto:
    // 28 cuadros con texto oscuro invisible). Sin relleno, el texto
    // oscuro se lee sobre la página blanca. Un panel negro real lleva
    // texto claro: si algún renglón es claro, el negro se conserva.
    // Una caja vacía también lo conserva (es un elemento de diseño,
    // no texto tapado).
    let relleno_xml = match relleno {
        Some((0, 0, 0)) if cuadro_negro_es_fondo_mal_leido(parrafos) => {
            "<a:noFill/>".to_string()
        }
        Some((r, g, b)) => format!(
            "<a:solidFill><a:srgbClr val=\"{:02X}{:02X}{:02X}\"/></a:solidFill>",
            r, g, b
        ),
        // (v0.59, R8) Sin relleno, explícito: sin elemento de
        // relleno Word resuelve el de `wps:style` (tema que este
        // DOCX no lleva) y la caja queda indefinida.
        None => "<a:noFill/>".to_string(),
    };
    let linea_xml = match borde {
        Some(((r, g, b), grosor)) => format!(
            "<a:ln w=\"{}\"><a:solidFill><a:srgbClr val=\"{:02X}{:02X}{:02X}\"/></a:solidFill></a:ln>",
            emu(grosor).max(1),
            r,
            g,
            b
        ),
        None => "<a:ln><a:noFill/></a:ln>".to_string(),
    };
    let mut contenido = String::new();
    if parrafos.is_empty() {
        contenido.push_str("<w:p/>");
    } else {
        for par in parrafos {
            contenido.push_str(&xml_parrafo(
                &par.corridas,
                par.estilo,
                par.lista,
                0.0,
                -1.0,
                par.centrado,
                false,
                0.0,
                None,
                false,
                None,
                None,
                None,
                false,
                0.0,
                false,
                ctx,
                false,
                &[],
                &[],
                None,
                true,
            ));
        }
    }
    // (v0.71, R56) El giro va en a:xfrm rot (60000avos de grado,
    // horario, como en las formas de la v0.66); a:ext conserva el
    // tamaño sin girar y wp:extent lleva la caja envolvente.
    // (v0.94, R145) Panel redondeado con texto: roundRect con
    // el adj de su radio medido, no rect.
    let geom_xml = if radio_pt > 0.5 {
        geom_pastilla(radio_pt, ancho_pt, alto_pt)
    } else {
        "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>".to_string()
    };
    let rot_xml = if rotacion_grados.abs() > 0.5 {
        format!(" rot=\"{}\"", (rotacion_grados * 60000.0).round() as i64)
    } else {
        String::new()
    };
    format!(
        r##"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvPr id="{id}" name="Cuadro de texto {id}"/><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm{rot}><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>{geom}{relleno}{linea}</wps:spPr><wps:txbx><w:txbxContent>{contenido}</w:txbxContent></wps:txbx><wps:bodyPr lIns="0" rIns="0" tIns="0" bIns="0"/></wps:wsp></a:graphicData></a:graphic>"##,
        id = id_dibujo,
        rot = rot_xml,
        cx = cx,
        cy = cy,
        geom = geom_xml,
        relleno = relleno_xml,
        linea = linea_xml,
        contenido = contenido
    )
}

/// Cuadro de texto anclado DELANTE del texto (v0.11), en su posición
/// absoluta de la página: el cuadro tiene una posición fija en el PDF
/// y se ancla ahí, como las formas de la v0.10.
fn xml_cuadro_texto_anclado(
    parrafos: &[ParrafoTexto],
    x_pt: f32,
    y_pt: f32,
    ancho_pt: f32,
    alto_pt: f32,
    borde: Option<((u8, u8, u8), f32)>,
    relleno: Option<(u8, u8, u8)>,
    // (v0.53) Ancla relativa al párrafo portador: el cuadro viaja con
    // su texto al repaginar, como las formas con ancla_parrafo.
    ancla_parrafo: bool,
    rotacion_grados: f32,
    radio_pt: f32,
    id_dibujo: u32,
    ctx: &Ctx,
) -> String {
    let ox = emu(x_pt);
    let oy = emu(y_pt);
    // (v0.71, R56) Girado 90/270, la caja envolvente intercambia
    // ancho y alto; el gráfico conserva el tamaño sin girar.
    let girado = (rotacion_grados.abs() - 90.0).abs() < 1.0
        || (rotacion_grados.abs() - 270.0).abs() < 1.0;
    let (cx, cy) = if girado {
        (emu(alto_pt).max(1), emu(ancho_pt).max(1))
    } else {
        (emu(ancho_pt).max(1), emu(alto_pt).max(1))
    };
    let grafico = xml_cuadro_texto_grafico(
        parrafos,
        ancho_pt,
        alto_pt,
        borde,
        relleno,
        radio_pt,
        rotacion_grados,
        id_dibujo,
        ctx,
    );
    // (v0.53) Como xml_forma_anclada: relativa al portador (dx desde
    // el margen, dy desde el párrafo) o absoluta de página.
    let (rel_h, rel_v) = if ancla_parrafo {
        ("margin", "paragraph")
    } else {
        ("page", "page")
    };
    format!(
        r#"<w:drawing><wp:anchor xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="{id}" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="{rel_h}"><wp:posOffset>{ox}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="{rel_v}"><wp:posOffset>{oy}</wp:posOffset></wp:positionV><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapNone/><wp:docPr id="{id}" name="Cuadro de texto {id}"/><wp:cNvGraphicFramePr/>{grafico}</wp:anchor></w:drawing>"#,
        rel_h = rel_h,
        rel_v = rel_v,
        ox = ox,
        oy = oy,
        cx = cx,
        cy = cy,
        id = id_dibujo,
        grafico = grafico
    )
}

/// Cuadro de texto en línea (v0.59, R7): mismo gráfico que el
/// anclado, envuelto en `wp:inline` en vez de `wp:anchor` (como
/// `xml_forma_en_linea`).
fn xml_cuadro_texto_en_linea(
    parrafos: &[ParrafoTexto],
    ancho_pt: f32,
    alto_pt: f32,
    borde: Option<((u8, u8, u8), f32)>,
    relleno: Option<(u8, u8, u8)>,
    radio_pt: f32,
    id_dibujo: u32,
    ctx: &Ctx,
) -> String {
    let cx = emu(ancho_pt).max(1);
    let cy = emu(alto_pt).max(1);
    let grafico = xml_cuadro_texto_grafico(
        parrafos, ancho_pt, alto_pt, borde, relleno, radio_pt, 0.0, id_dibujo, ctx,
    );
    format!(
        r#"<w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="{id}" name="Cuadro de texto {id}"/><wp:cNvGraphicFramePr/>{grafico}</wp:inline></w:drawing>"#,
        cx = cx,
        cy = cy,
        id = id_dibujo,
        grafico = grafico
    )
}

fn xml_parrafo(
    corridas: &[Corrida],
    estilo: Estilo,
    lista: Option<Lista>,
    antes_pt: f32,
    despues_parrafo_pt: f32,
    centrado: bool,
    // (v0.84, R120) Justificado medido (jc=both) y sangría
    // francesa medida de referencia (w:ind left+hanging).
    justificado: bool,
    colgante_pt: f32,
    // Sangría derecha (v0.18): Some(pt) = estrechamiento por la
    // derecha (w:ind w:right). NO implica alineación: la alineación
    // a la derecha va en `alineacion_derecha` (v0.39). None = sin
    // sangría derecha. Los párrafos de celda no lo usan (None).
    sangria_derecha_pt: Option<f32>,
    // (v0.39) Alineación a la derecha medida (ver
    // alineacion_derecha en documento_logico.rs): true = jc=right.
    // Una sangría derecha sin esto solo estrecha el párrafo y el
    // texto sigue a la izquierda.
    alineacion_derecha: bool,
    sombreado: Option<&str>,
    // Capitular (v0.31): Some(n) = la primera letra es capitular y
    // ocupa n renglones (w:framePr w:dropCap="drop"). None = normal.
    capitular: Option<u32>,
    // Sangría izquierda (v0.31): Some(pt) = párrafo estrechado por la
    // izquierda (w:ind w:left). None = sin sangría.
    sangria_izquierda_pt: Option<f32>,
    // No partirse del párrafo siguiente (v0.31): w:keepNext.
    keep_next: bool,
    // Paso de línea medido del PDF (v0.35): > 0 = interlineado exacto
    // de este párrafo (en puntos); 0 = factor del documento.
    paso_linea_pt: f32,
    // (v0.49, W3) Línea exacta del panel impuesto: true = el paso lo
    // fijó ajustar_pagina_panel por recurrencia; se emite
    // lineRule="exact" aunque el paso sea menor que 1,2× el tamaño
    // y w:before="0" para anular el antes del estilo del título.
    linea_exacta_panel: bool,
    ctx: &Ctx,
    salto_antes: bool,
    // Ids de los comentarios anclados a este párrafo (v0.11).
    comentarios: &[u32],
    // Marcadores internos pendientes (v0.15, Paquete C): (id, nombre).
    // Se escriben al inicio del párrafo, antes de las corridas.
    marcadores: &[(u32, String)],
    // Borde inferior (v0.37): true si el PDF trae una regla larga
    // justo debajo de este título (w:pBdr).
    borde_inferior: Option<((u8, u8, u8), f32)>,
    // (v0.76, R74) Párrafo dentro de una forma/cuadro (txbxContent):
    // espaciado cero explícito, sin heredar el after=120 del estilo
    // Normal que descentraba el nombre en su cápsula.
    en_forma: bool,
) -> String {
    // (v0.43) Tamaño del estilo de este párrafo, en puntos: la
    // referencia para omitir el w:sz de las corridas en modo limpio.
    // Normal = cuerpo medido (10 pt si no se midió); títulos = 18/14/13.
    let tamano_estilo_pt = match estilo {
        Estilo::Normal | Estilo::Referencia => {
            if ctx.tamano_cuerpo_pt > 0.0 {
                ctx.tamano_cuerpo_pt
            } else {
                10.0
            }
        }
        Estilo::Titulo1 => 18.0,
        Estilo::Titulo2 => 14.0,
        Estilo::Titulo3 => 13.0,
    };
    let mut s = String::new();
    // (v0.42, punto 10) Los hijos del pPr se acumulan en el
    // constructor PPr y se serializan en el orden del esquema
    // (CT_PPr): pStyle < keepNext < pageBreakBefore < framePr <
    // numPr < pBdr < shd < spacing < ind < jc. En v0.41 se
    // concatenaban en el orden en que se calculaban y 446 párrafos
    // del Cosmos salían fuera de orden (ind antes de spacing,
    // jc antes de ind, ind antes de framePr).
    let mut ppr = PPr::new();
    // (v0.90, R139) Párrafo mayoritariamente RTL: w:bidi declara su
    // dirección base (el PPr lo ordena en su sitio de CT_PPr); sin
    // él, un párrafo árabe se alinea y ordena como LTR.
    let letras_rtl = corridas
        .iter()
        .flat_map(|c| c.texto.chars())
        .filter(|c| es_rtl_fuerte(*c))
        .count();
    let letras_ltr = corridas
        .iter()
        .flat_map(|c| c.texto.chars())
        .filter(|c| es_ltr_fuerte(*c))
        .count();
    if letras_rtl > letras_ltr {
        ppr = ppr.con("w:bidi", "<w:bidi/>");
    }
    match estilo {
        Estilo::Titulo1 => ppr = ppr.con("w:pStyle", "<w:pStyle w:val=\"Heading1\"/>"),
        Estilo::Titulo2 => ppr = ppr.con("w:pStyle", "<w:pStyle w:val=\"Heading2\"/>"),
        Estilo::Titulo3 => ppr = ppr.con("w:pStyle", "<w:pStyle w:val=\"Heading3\"/>"),
        // (v0.61, R18) Entrada de bibliografía: estilo propio con
        // sangría francesa (ver styles.xml).
        Estilo::Referencia => ppr = ppr.con("w:pStyle", "<w:pStyle w:val=\"Referencia\"/>"),
        Estilo::Normal => {}
    }
    // (v0.31) No partirse del párrafo siguiente (figura + leyenda).
    if keep_next {
        ppr = ppr.con("w:keepNext", "<w:keepNext/>");
    }
    // Salto de página antes de este párrafo (fin de página del PDF):
    // se escribe aquí y no como párrafo vacío con el salto, porque
    // ese párrafo, cuando la página anterior quedó justo llena, se
    // quedaba solo en una página nueva y dejaba una en blanco.
    if salto_antes {
        ppr = ppr.con("w:pageBreakBefore", "<w:pageBreakBefore/>");
    }
    // (v0.31) Capitular: la primera letra ocupa n renglones. El
    // framePr va en el pPr del párrafo.
    if let Some(n) = capitular {
        ppr = ppr.con(
            "w:framePr",
            format!("<w:framePr w:dropCap=\"drop\" w:lines=\"{}\"/>", n),
        );
    }
    if let Some(l) = lista {
        ppr = ppr.con(
            "w:numPr",
            format!(
                "<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"{}\"/></w:numPr>",
                l.nivel, l.num_id
            ),
        );
    }
    // (v0.37) Borde inferior del título (regla larga del PDF justo
    // debajo). (v0.77, R83) Con el color y el grosor medidos de
    // la línea dibujada: w:sz en octavos de punto.
    if let Some(((r, g, b), grosor)) = borde_inferior {
        let sz = (grosor.clamp(0.25, 6.0) * 8.0).round() as i32;
        ppr = ppr.con(
            "w:pBdr",
            format!(
                "<w:pBdr><w:bottom w:val=\"single\" w:sz=\"{}\" w:space=\"1\" w:color=\"{:02X}{:02X}{:02X}\"/></w:pBdr>",
                sz, r, g, b
            ),
        );
    }
    // Sombreado por degradado (v0.6): el fondo del párrafo, aproximado
    // con el color dominante del degradado del PDF. En modo limpio
    // (v0.43) se omite: el párrafo hereda el fondo del estilo (ninguno).
    if let Some(hex) = sombreado {
        if !ctx.limpio {
            ppr = ppr.con(
                "w:shd",
                format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", hex),
            );
        }
    }
    // (v0.39) Las sangrías izquierda y derecha son independientes y
    // se escriben las dos cuando existen: antes, la derecha iba en
    // un else-if y una leyenda con ambas perdía la izquierda.
    // (v0.42) Van en UN solo w:ind: el esquema admite un solo ind
    // por pPr; en v0.41 se emitían dos elementos cuando existían
    // las dos sangrías.
    let mut ind_atributos = String::new();
    // (v0.84, R119/R120) Sangría medida de lista o francesa de
    // referencia: el w:ind directo manda sobre la numeración y
    // sobre el estilo Referencia.
    if let Some(l) = lista.filter(|l| l.sangria_texto_pt >= 0.0) {
        ind_atributos.push_str(&format!(
            " w:left=\"{}\" w:hanging=\"{}\"",
            (l.sangria_texto_pt * 20.0).round() as i32,
            (l.colgante_pt.max(0.0) * 20.0).round() as i32
        ));
    } else if colgante_pt > 0.0 {
        ind_atributos.push_str(&format!(
            " w:left=\"{}\" w:hanging=\"{}\"",
            (colgante_pt * 20.0).round() as i32,
            (colgante_pt * 20.0).round() as i32
        ));
    } else if let Some(izq) = sangria_izquierda_pt {
        // (v0.31) Párrafo estrechado por la izquierda (leyenda en
        // columna lateral): sangría izquierda sin cambiar la
        // justificación (sigue a la izquierda).
        if izq > 0.0 {
            ind_atributos.push_str(&format!(" w:left=\"{}\"", (izq * 20.0).round() as i32));
        }
    }
    if let Some(sangria) = sangria_derecha_pt {
        if sangria > 0.0 {
            ind_atributos.push_str(&format!(" w:right=\"{}\"", (sangria * 20.0).round() as i32));
        }
    }
    // (v0.43) En modo limpio las sangrías medidas se omiten: el
    // párrafo va a ancho completo y hereda la sangría del estilo.
    if !ctx.limpio && !ind_atributos.is_empty() {
        ppr = ppr.con("w:ind", format!("<w:ind{}/>", ind_atributos));
    }
    if centrado {
        ppr = ppr.con("w:jc", "<w:jc w:val=\"center\"/>");
    } else if alineacion_derecha {
        // (v0.39) Solo la alineación medida escribe jc=right: una
        // sangría derecha que solo estrecha (leyenda en columna)
        // no alinea el texto a la derecha.
        ppr = ppr.con("w:jc", "<w:jc w:val=\"right\"/>");
    } else if justificado {
        // (v0.84, R120) Justificado medido en el PDF.
        ppr = ppr.con("w:jc", "<w:jc w:val=\"both\"/>");
    }
    // Espaciado medido del PDF (v0.4): los párrafos del cuerpo llevan su
    // paso de línea exacto y su espacio-después medido; sin esto el
    // documento salía más compacto que el original y cambiaba la
    // paginación. Los títulos llevan su "antes" medido solo cuando
    // abren el documento (en LibreOffice el "antes" se ignora tras un
    // salto de página, así que en los demás títulos manda el estilo).
    let mut spacing_xml: Option<String> = None;
    match estilo {
        Estilo::Normal | Estilo::Referencia => {
            if ctx.paso_cuerpo > 0.0 {
                // (v0.31) Con capitular, la primera corrida es la letra
                // grande: el interlineado del párrafo es el del cuerpo,
                // no el de la letra (si no, salía ~3× más alto).
                let resto: &[Corrida] = if capitular.is_some() && !corridas.is_empty() {
                    &corridas[1..]
                } else {
                    corridas
                };
                let tam_max = resto
                    .iter()
                    .map(|c| c.tamano)
                    .fold(0.0f32, f32::max)
                    .max(6.0);
                // (v0.35) El paso medido del párrafo manda sobre el
                // factor del documento: una leyenda de 7 pt con paso
                // 10.3 pt no cabe en los 9 pt del factor del cuerpo.
                // (v0.43, punto 5) Nunca lineRule="exact" con un paso
                // menor que 1,2× el tamaño máximo del párrafo (un paso
                // de 7 pt con fuente de 4 pt solapaba el texto legal
                // del pie de la boleta), y nunca exact sin paso medido
                // entre ≥2 baselines de ESTE párrafo: un párrafo de
                // una sola línea lleva lineRule="auto" (line=240).
                // (v0.49, W3) Exención: en un panel impuesto, el paso
                // lo fijó la recurrencia (ley 0,2/0,8) y la guarda
                // 1,2× no vale — el título de la portada necesita
                // 10 pt con fuente de 29 pt.
                // (v0.75, R71, correspondencia de páginas) El paso
                // medido entre baselines del PDF es la altura real
                // del renglón: emitirlo exacto cuando es coherente
                // con el tamaño (≥1,02×) en vez de exigir 1,2× y
                // caer al sencillo de Word (~1,15–1,2×), que
                // inflaba cada página de prosa y rompía la
                // correspondencia página PDF = página Word
                // (pesado: 43 pp con sencillo, 40 con el paso
                // medido exacto, medido en el render de prueba).
                // (v0.85, R125) Párrafo de una sola línea (sin paso
                // propio medido): hereda el paso exacto del cuerpo
                // (factor mediano del documento × su tamaño) en vez
                // del sencillo de Word. El sencillo (~1,15×) no es
                // el paso del PDF: en el demo (paso 15,45 pt a
                // 11 pt = 1,40×) cada párrafo de una línea perdía
                // ~2 pt y el contenido subía en cascada (dy −6 pt
                // ya en la lista); en un documento apretado
                // (1,10×) el sencillo inflaba cada línea suelta.
                // Guarda: factor coherente 1,02–1,80×.
                // Guarda medida: solo ítems de lista y factor
                // ≥1,30× (claramente sobre el sencillo de Word
                // ~1,17–1,20×; con factor ~1,20 el sencillo ya
                // aproxima el paso y el exacto solo movía la
                // cascada: pesado orden 71,1→70,9%). Fuera de
                // lista el antes/después medidos ya pagan la
                // distancia entre bases y el exacto la duplicaba
                // (catálogo 48→31, artículo orden 85,0→75,9%);
                // en lista el después es la mediana de la lista
                // (0 en demo/informe) y la distancia entre ítems
                // ES el paso, que el sencillo acortaba.
                let hereda_paso = paso_linea_pt <= 0.0
                    && lista.is_some()
                    && (1.30..=1.80).contains(&ctx.paso_cuerpo);
                let exacto = hereda_paso
                    || (paso_linea_pt > 0.0
                        && (linea_exacta_panel || paso_linea_pt >= 1.02 * tam_max));
                let linea = if paso_linea_pt > 0.0 {
                    (paso_linea_pt * 20.0).round() as i32
                } else {
                    (ctx.paso_cuerpo * tam_max * 20.0).round() as i32
                };
                let (linea, regla) = if exacto {
                    (linea, "exact")
                } else {
                    (240, "auto")
                };
                // El espacio-después de ESTE párrafo, medido del PDF,
                // manda sobre la mediana del documento (v0.4); en listas
                // sigue mandando la mediana de la lista. (v0.55, R2b)
                // Un párrafo SIN después medido (último de su lote: lo
                // que sigue no es una línea de texto) NO lleva la
                // mediana del documento: ese valor plano se pagaba
                // encima del paso en cada frontera de lote (223
                // párrafos del Chromium llevaban 5,0 pt sin medir,
                // 1.115 pt de altura que el PDF no tiene); lleva 0 y
                // el hueco al bloque siguiente lo ponen el antes del
                // bloque siguiente, el espaciador o la altura del
                // bloque intermedio. Si nada se midió en el documento,
                // vale el 6 pt del estilo (red de seguridad v0.4).
                let despues_pt = if lista.is_some() {
                    if ctx.despues_lista_pt >= 0.0 {
                        ctx.despues_lista_pt
                    } else if despues_parrafo_pt >= 0.0 {
                        despues_parrafo_pt
                    } else {
                        0.0
                    }
                } else if despues_parrafo_pt >= 0.0 {
                    despues_parrafo_pt
                } else if ctx.despues_cuerpo_pt >= 0.0 {
                    0.0
                } else {
                    6.0
                };
                let despues = (despues_pt * 20.0).round() as i32;
                // (v0.49, W3) En un panel impuesto el antes se escribe
                // siempre como 0: anula el antes del estilo (Normal no
                // trae, pero el título sí: 12 pt en Heading1) y la
                // recurrencia ya cuenta el hueco completo.
                // (v0.77, R80) Antes explícito siempre (0 si no se
                // midió): ningún párrafo de flujo hereda el antes
                // de su estilo (Heading1 12 pt, Heading2 10 pt),
                // que no es un hueco medido del PDF.
                let antes = if linea_exacta_panel {
                    0
                } else {
                    (antes_pt.max(0.0) * 20.0).round() as i32
                };
                spacing_xml = Some(format!(
                    "<w:spacing w:before=\"{}\" w:after=\"{}\" w:line=\"{}\" w:lineRule=\"{}\"/>",
                    antes, despues, linea, regla
                ));
            } else if despues_parrafo_pt >= 0.0 {
                // Sin paso de cuerpo medido (p. ej. documento con un
                // solo párrafo por bloque): interlineado sencillo del
                // estilo y el espacio-después medido de este párrafo.
                // Sin esto, todos los párrafos heredaban after=120 del
                // estilo Normal y el espaciado del original se perdía.
                // El antes medido (párrafo tras una tabla) también se
                // escribe aquí, en el mismo elemento spacing.
                let despues = (despues_parrafo_pt * 20.0).round() as i32;
                let antes = (antes_pt.max(0.0) * 20.0).round() as i32;
                spacing_xml = Some(format!(
                    "<w:spacing w:before=\"{}\" w:after=\"{}\" w:line=\"240\" w:lineRule=\"auto\"/>",
                    antes, despues
                ));
            } else if antes_pt > 0.0 {
                // Solo antes medido (sin después): se escribe solo.
                let antes = (antes_pt * 20.0).round() as i32;
                spacing_xml = Some(format!("<w:spacing w:before=\"{}\"/>", antes));
            }
        }
        _ => {
            // Títulos: el antes medido (solo cuando abren el documento)
            // y el después medido (que manda sobre el del estilo).
            // (v0.49, W3) En un panel impuesto, el paso lo fijó la
            // recurrencia: se escribe la línea exacta y w:before="0"
            // para anular el antes del estilo (12 pt en Heading1),
            // que rompería la recurrencia.
            // (v0.77, R80) Antes/después explícitos siempre: el
            // antes del estilo de título (12/10/8 pt) no es un
            // hueco medido y desplazaba cada título de diagrama
            // 12 pt (la etiqueta de la pág. 8, clasificada
            // Heading2, 10 pt más). El hueco real ya va en el
            // después medido del párrafo anterior o en el antes
            // medido de este; sin medir, 0.
            let mut partes: Vec<String> = Vec::new();
            if linea_exacta_panel {
                partes.push("w:before=\"0\"".to_string());
            } else {
                partes.push(format!(
                    "w:before=\"{}\"",
                    (antes_pt.max(0.0) * 20.0).round() as i32
                ));
            }
            partes.push(format!(
                "w:after=\"{}\"",
                (despues_parrafo_pt.max(0.0) * 20.0).round() as i32
            ));
            if linea_exacta_panel && paso_linea_pt > 0.0 {
                partes.push(format!(
                    "w:line=\"{}\" w:lineRule=\"exact\"",
                    (paso_linea_pt * 20.0).round() as i32
                ));
            } else if borde_inferior.is_some() {
                // (v0.77, R80) Título de lámina con línea dibujada
                // bajo él, de una línea en el PDF (sin
                // paso medido entre baselines): caja de línea
                // exacta de 1,08× su tamaño. Con sencillo de Word
                // la caja crece ~1,2× y el glifo cae ~3 pt bajo
                // su sitio medido (título de lámina dy +3,3 en
                // WordCraft; con 1,08×, en sitio en ambos
                // renderizadores). Un título de varias líneas
                // trae paso medido y no pasa por aquí.
                let tam_max = corridas
                    .iter()
                    .map(|c| c.tamano)
                    .fold(0.0f32, f32::max);
                if tam_max > 0.0 {
                    partes.push(format!(
                        "w:line=\"{}\" w:lineRule=\"exact\"",
                        (1.08 * tam_max * 20.0).round() as i32
                    ));
                }
            }
            if !partes.is_empty() {
                spacing_xml = Some(format!("<w:spacing {}/>", partes.join(" ")));
            }
        }
    }
    // (v0.76, R74) Dentro de una forma el espaciado es cero
    // explícito (before/after 0, sencillo): qué pasa — sin
    // w:spacing el párrafo heredaba after="120" (6 pt) del estilo
    // Normal; por qué importa — con anchor="ctr" ese hueco
    // descentra el nombre dentro de su cápsula y en cajas bajas
    // lo empuja contra el borde. El constructor PPr lo ordena
    // pStyle < spacing < jc según el esquema.
    if en_forma {
        // (v0.86, R128) Dentro de una forma el antes/después es
        // cero, pero el paso medido del párrafo se conserva
        // exacto: forzar sencillo (240 auto) comprimía el resumen
        // del artículo (paso 15,75 medido -> 12,1 rendido, dy
        // +5,5 en la 1ª línea y -9,0 en la última). Sin paso
        // medido vale el sencillo de R74.
        let tam_max_forma = corridas.iter().map(|c| c.tamano).fold(0.0f32, f32::max);
        // Guarda medida: solo paso claramente sobre el sencillo
        // (>=1,35x tamaño); con paso ~1,2x el exacto movía la
        // cascada del demo (230->216 en sitio).
        spacing_xml = Some(if paso_linea_pt >= 1.35 * tam_max_forma && tam_max_forma > 0.0 {
            format!(
                "<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"{}\" w:lineRule=\"exact\"/>",
                (paso_linea_pt * 20.0).round() as i32
            )
        } else {
            "<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/>"
                .to_string()
        });
    } else if ctx.limpio {
        // (v0.43) En modo limpio el espaciado medido se omite entero:
        // el párrafo hereda el espaciado del estilo Normal o del título.
        spacing_xml = None;
    }
    if let Some(spacing) = spacing_xml {
        ppr = ppr.con("w:spacing", spacing);
    }
    s.push_str("<w:p>");
    s.push_str(&ppr.a_xml());
    // Marcadores internos (v0.15, Paquete C): al inicio del párrafo.
    s.push_str(&xml_marcadores(marcadores));
    // Rangos de comentario (v0.11): cada comentario anclado a este
    // párrafo envuelve sus corridas; la referencia va al final.
    for id in comentarios {
        s.push_str(&format!("<w:commentRangeStart w:id=\"{}\"/>", id));
    }
    if corridas.is_empty() {
        s.push_str("<w:r/>");
    } else {
        s.push_str(&xml_corridas_parrafo(corridas, ctx, tamano_estilo_pt));
    }
    for id in comentarios.iter().rev() {
        s.push_str(&format!("<w:commentRangeEnd w:id=\"{}\"/>", id));
    }
    for id in comentarios {
        s.push_str(&format!(
            "<w:r><w:rPr><w:rStyle w:val=\"CommentReference\"/><w:sz w:val=\"16\"/><w:szCs w:val=\"16\"/></w:rPr><w:commentReference w:id=\"{}\"/></w:r>",
            id
        ));
    }
    s.push_str("</w:p>");
    s
}

/// Una celda: una línea de corridas = un párrafo dentro de la celda.
/// `tc_tb_dxa` es el relleno vertical medido de la tabla (arriba y
/// abajo, en dxa): si es 0 la celda no lleva relleno vertical.
fn xml_celda(
    celda: &Celda,
    ancho_dxa: i32,
    ctx: &Ctx,
    mantener_con_siguiente: bool,
    tc_tb_dxa: i32,
) -> String {
    let mut s = String::new();
    s.push_str("<w:tc><w:tcPr>");
    s.push_str(&format!("<w:tcW w:w=\"{}\" w:type=\"dxa\"/>", ancho_dxa));
    if celda.grid_span > 1 {
        s.push_str(&format!("<w:gridSpan w:val=\"{}\"/>", celda.grid_span));
    }
    match celda.v_merge {
        VMerge::Inicio => s.push_str("<w:vMerge w:val=\"restart\"/>"),
        VMerge::Continuacion => s.push_str("<w:vMerge/>"),
        VMerge::Ninguno => {}
    }
    // Fila de título: sin bordes (en el PDF va suelta, sin caja ni
    // línea) y con más margen inferior: el hueco entre el título y la
    // parte superior de la tabla es de ~12 pt en el original, y sin
    // ese margen la línea superior de la tabla quedaría pegada al
    // título. El margen superior es el relleno medido de la tabla
    // (casi siempre 0); el inferior es ese hueco, no relleno de celda.
    if celda.sin_bordes {
        s.push_str("<w:tcBorders><w:top w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/><w:left w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/><w:bottom w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/><w:right w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/><w:insideH w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/><w:insideV w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/></w:tcBorders>");
    }
    // Sombreado solo si el PDF trae un relleno real en esta celda
    // (celda.sombreado, detectado en reconstrucción); nunca se inventa
    // un fondo: el azul claro D9E2F3 que se escribía antes en los
    // encabezados no existía en el PDF. En CT_TcPr va DESPUÉS de
    // tcBorders (v0.43, punto 10); en v0.42 iba antes. (v0.43, padrón:
    // al moverlo tras tcBorders quedó DENTRO de la rama sin_bordes y
    // las celdas normales — sin_bordes=false — perdieron su sombreado:
    // el padrón salía sin ningún gris, ni el real del encabezado.)
    if let Some(fill) = &celda.sombreado {
        s.push_str(&format!(
            "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>",
            fill
        ));
    }
    // (v0.79, R103) Inset horizontal sin doble pago: si la celda ya
    // lleva sangría izquierda medida, ese es el inset del PDF; el
    // tcMar fijo de 100 dxa lo pagaba otra vez y el texto útil se
    // estrechaba hasta partir renglones que en el PDF cabían (pie
    // de foto en tabla línea a línea: partía por 1,3 pt).
    let tc_izq_dxa = if celda.sangria_izquierda_pt > 0.0 { 0 } else { 100 };
    if celda.sin_bordes {
        s.push_str(&format!("<w:tcMar><w:top w:w=\"{}\" w:type=\"dxa\"/><w:bottom w:w=\"180\" w:type=\"dxa\"/><w:left w:w=\"{}\" w:type=\"dxa\"/><w:right w:w=\"100\" w:type=\"dxa\"/></w:tcMar>", tc_tb_dxa, tc_izq_dxa));
    } else {
        // Relleno vertical medido del PDF (0 si el original no tiene):
        // el 40/40 dxa fijo de antes sumaba 4 pt por fila que el
        // original no tiene y hacía la tabla más alta.
        s.push_str(&format!("<w:tcMar><w:top w:w=\"{}\" w:type=\"dxa\"/><w:bottom w:w=\"{}\" w:type=\"dxa\"/><w:left w:w=\"{}\" w:type=\"dxa\"/><w:right w:w=\"100\" w:type=\"dxa\"/></w:tcMar>", tc_tb_dxa, tc_tb_dxa, tc_izq_dxa));
    }
    s.push_str("</w:tcPr>");
    if celda.v_merge == VMerge::Continuacion || celda.lineas.is_empty() {
        // (v0.86, R131 rechazada con evidencia) Celda vacía con
        // párrafo mínimo de 1 pt: en el pesado no bajaba páginas
        // y en el demo movía la cascada (230->216 en sitio); la
        // celda vacía sostiene el alto medido de su fila.
        s.push_str("<w:p/>");
    } else {
        let n_lineas_celda = celda.lineas.len();
        for (idx_linea, linea) in celda.lineas.iter().enumerate() {
            // Interlineado de la celda: si el medido es cercano al
            // sencillo (<= 1.12×), el original es sencillo con 1 pt
            // antes y después por celda (before=20, after=20, line=240);
            // el múltiplo medido (1.08×) sobreestima el sencillo porque
            // el paso entre renglones incluye esos 2 pt de margen. Con
            // interlineado mayor se conserva el múltiplo medido.
            // (v0.42, punto 10) pPr por el constructor PPr: keepNext
            // < spacing < jc. En v0.41 salía spacing, jc, keepNext.
            // (v0.79, R103) El 1 pt antes/después es relleno de la
            // CELDA, no de cada renglón: pagarlo por línea-celda
            // inflaba cada fila 2 pt por renglón (en celdas de
            // 5 pt, +30% de alto). Antes solo en la primera línea
            // y después solo en la última.
            let spacing_celda = if ctx.interlineado <= 1.12 {
                format!(
                    "<w:spacing w:before=\"{}\" w:after=\"{}\" w:line=\"240\" w:lineRule=\"auto\"/>",
                    if idx_linea == 0 { 20 } else { 0 },
                    if idx_linea + 1 == n_lineas_celda { 20 } else { 0 },
                )
            } else {
                let linea_w = (ctx.interlineado * 240.0).round() as i32;
                format!(
                    "<w:spacing w:after=\"0\" w:line=\"{}\" w:lineRule=\"auto\"/>",
                    linea_w
                )
            };
            // Alineación por columna (v0.11): derecha o centro cuando
            // la columna la tiene; si es izquierda, manda el centrado
            // por celda ya detectado.
            let jc_celda = match celda.alineacion {
                AlineacionCelda::Derecha => "<w:jc w:val=\"right\"/>",
                AlineacionCelda::Centro => "<w:jc w:val=\"center\"/>",
                AlineacionCelda::Izquierda => {
                    if celda.centrado {
                        "<w:jc w:val=\"center\"/>"
                    } else {
                        ""
                    }
                }
            };
            // (v0.49, W2) Sangría izquierda medida de la celda de
            // pie (Celda.sangria_izquierda_pt): el texto empieza
            // donde empezaba en el PDF respecto al borde izquierdo
            // de su columna, para que no caiga fuera de la forma de
            // fondo que lo cubre cuando la tabla se escala.
            let ind_celda = if celda.sangria_izquierda_pt > 0.0 {
                format!(
                    "<w:ind w:left=\"{}\"/>",
                    (celda.sangria_izquierda_pt * 20.0).round() as i32
                )
            } else {
                String::new()
            };
            // La fila de encabezado se mantiene con la fila siguiente
            // (keepNext): una tabla que empieza al pie de la página no
            // deja su encabezado huérfano solo abajo; el encabezado
            // baja con la primera fila de datos a la página siguiente.
            s.push_str("<w:p>");
            s.push_str(
                &PPr::new()
                    .con_si(mantener_con_siguiente, "w:keepNext", "<w:keepNext/>")
                    .con("w:spacing", spacing_celda)
                    .con("w:ind", ind_celda)
                    .con("w:jc", jc_celda)
                    .a_xml(),
            );
            if linea.is_empty() {
                s.push_str("<w:r/>");
            } else {
                s.push_str(&xml_corridas_parrafo(
                    linea,
                    ctx,
                    if ctx.tamano_cuerpo_pt > 0.0 {
                        ctx.tamano_cuerpo_pt
                    } else {
                        10.0
                    },
                ));
            }
            s.push_str("</w:p>");
        }
    }
    s.push_str("</w:tc>");
    s
}

/// Una fila de celdas, siguiendo la posición de columna (gridSpan).
/// `es_encabezado` repite la fila al partir la tabla (tblHeader);
/// `keep_next` mantiene sus párrafos con la fila siguiente (keepNext).
/// La fila de título lleva keep_next sin tblHeader: no se repite.
/// `con_bordes` dice si la tabla trae bordes dibujados en el PDF
/// (tabla real) o es una tabla detectada por alineación. `alto_fila_pt`
/// es la altura estimada de la fila (nº de renglones × tamaño × 1.3).
/// cantSplit (v0.20): solo en la fila de título, en el encabezado y
/// en las filas cortas de tablas reales. Una tabla detectada por
/// alineación nunca lleva cantSplit (sus filas son renglones de texto
/// corrido: con cantSplit, una tabla que no cabe empuja a la página
/// siguiente y deja huecos enormes — el Cosmos: 3.106 cantSplit y 632
/// páginas en LibreOffice) y una fila alta tampoco (una fila más alta
/// que el hueco que queda en la página no cabe entera en ningún lado).
fn xml_fila(
    celdas: &[Celda],
    anchos_dxa: &[i32],
    ctx: &Ctx,
    es_encabezado: bool,
    keep_next: bool,
    tc_tb_dxa: i32,
    con_bordes: bool,
    alto_fila_pt: f32,
) -> String {
    let mut s = String::new();
    s.push_str("<w:tr>");
    // Ninguna fila se parte entre páginas salvo que sea alta o la
    // tabla no tenga bordes reales (ver arriba).
    s.push_str("<w:trPr>");
    // (v0.43, punto 10) En CT_TrPr, cantSplit va antes de tblHeader;
    // en v0.42 iban al revés en las filas de encabezado.
    if es_encabezado || keep_next || (con_bordes && alto_fila_pt <= 100.0) {
        s.push_str("<w:cantSplit w:val=\"true\"/>");
    }
    if es_encabezado {
        s.push_str("<w:tblHeader w:val=\"true\"/>");
    }
    s.push_str("</w:trPr>");
    let mut col = 0usize;
    for celda in celdas {
        let span = celda.grid_span as usize;
        let fin = (col + span).min(anchos_dxa.len());
        let ancho: i32 = anchos_dxa[col..fin].iter().sum();
        s.push_str(&xml_celda(celda, ancho.max(20), ctx, keep_next, tc_tb_dxa));
        col += span;
    }
    s.push_str("</w:tr>");
    s
}

/// (v0.37) Texto concatenado de una celda (todas sus líneas).
fn texto_celda(celda: &Celda) -> String {
    let mut t = String::new();
    for linea in &celda.lineas {
        for c in linea {
            t.push_str(&c.texto);
        }
    }
    t
}

/// (v0.37) ¿Es un número corto de página (1-4 dígitos)? Los números
/// de página del índice son de este tipo. `texto` ya viene recortado.
fn es_numero_corto(texto: &str) -> bool {
    !texto.is_empty() && texto.len() <= 4 && texto.bytes().all(|b| b.is_ascii_digit())
}

/// (v0.37) Ancho necesario (dxa) para una columna de números de
/// página: el número más ancho a su tamaño de fuente (0,6 em por
/// dígito, conservador) + márgenes de celda (100+100 dxa) + respiro.
/// Sin esto, la columna de números del índice (392 dxa) no cabía
/// "17" a 10,5 pt y Word/LO lo partía en "1"+"7". None si la
/// columna no es solo de números (o está vacía).
fn ancho_columna_numero_dxa(celdas: &[&Celda]) -> Option<i32> {
    let mut necesario = 0i32;
    let mut hay = false;
    for celda in celdas {
        let texto = texto_celda(celda);
        let t = texto.trim();
        if t.is_empty() {
            continue;
        }
        if !es_numero_corto(t) {
            return None;
        }
        hay = true;
        let digitos = t.len() as f32;
        let tamano = celda
            .lineas
            .iter()
            .flatten()
            .map(|c| c.tamano)
            .fold(0.0f32, f32::max)
            .max(8.0);
        let pt = digitos * 0.6 * tamano + 10.0 + 2.0;
        necesario = necesario.max((pt * 20.0).ceil() as i32);
    }
    if hay {
        Some(necesario)
    } else {
        None
    }
}

/// (v0.37) Parte una línea de corridas en dos por el número final:
/// (título con sus puntos guía, número). Solo si el texto termina
/// en 1-4 dígitos y antes hay puntos guía (". ."). None si no es
/// una entrada de índice.
fn partir_linea_indice(linea: &[Corrida]) -> Option<(Vec<Corrida>, Vec<Corrida>)> {
    let texto: String = linea.iter().map(|c| c.texto.as_str()).collect();
    let bytes = texto.as_bytes();
    // Saltar espacios finales.
    let mut fin = bytes.len();
    while fin > 0 && (bytes[fin - 1] as char).is_whitespace() {
        fin -= 1;
    }
    // Racha de dígitos al final.
    let mut ini = fin;
    while ini > 0 && bytes[ini - 1].is_ascii_digit() {
        ini -= 1;
    }
    if ini == fin || fin - ini > 4 {
        return None;
    }
    // (v0.37, corrección) Si los dígitos van pegados a un punto o una
    // coma precedidos a su vez por un dígito ("3,388.8" → "8",
    // "44,45,72" → "72"), son parte de un número mayor — la parte
    // decimal o un separador de miles — no un número de página.
    if ini >= 2 {
        let previo = bytes[ini - 1];
        if (previo == b'.' || previo == b',') && bytes[ini - 2].is_ascii_digit() {
            return None;
        }
    }
    let antes = &texto[..ini];
    // (v0.37, corrección) El líder de puntos debe ser lo último antes
    // del número: entre el último ".." / ". ." y los dígitos solo puede
    // haber espacios. Sin esto, una fila estadística ("total ......
    // 44,45,72 2,054.6 ... 3,388.8") se partía a mitad de número porque
    // el líder estaba lejos del final.
    let mut fin_lider: Option<usize> = None;
    for pat in ["..", ". ."] {
        if let Some(i) = antes.rfind(pat) {
            let f = i + pat.len();
            fin_lider = Some(fin_lider.map_or(f, |v: usize| v.max(f)));
        }
    }
    let fin_lider = match fin_lider {
        Some(f) => f,
        None => return None,
    };
    if !antes[fin_lider..].trim().is_empty() {
        return None;
    }
    if antes.trim().is_empty() {
        return None;
    }
    // Repartir las corridas por el corte en `ini` (los dígitos son
    // ASCII, así que el byte es un borde de carácter válido).
    let mut titulo: Vec<Corrida> = Vec::new();
    let mut numero: Vec<Corrida> = Vec::new();
    let mut pos = 0usize;
    for c in linea {
        let f = pos + c.texto.len();
        if f <= ini {
            titulo.push(c.clone());
        } else if pos >= ini {
            numero.push(c.clone());
        } else {
            let corte = ini - pos;
            let mut t = c.clone();
            t.texto = c.texto[..corte].to_string();
            let mut n = c.clone();
            n.texto = c.texto[corte..].to_string();
            if !t.texto.is_empty() {
                titulo.push(t);
            }
            if !n.texto.is_empty() {
                numero.push(n);
            }
        }
        pos = f;
    }
    if titulo.is_empty() || numero.is_empty() {
        return None;
    }
    // El número son solo los dígitos: se normaliza a una corrida
    // (la primera del número, que lleva su formato).
    let num_txt: String = numero.iter().map(|c| c.texto.as_str()).collect();
    let num_txt = num_txt.trim().to_string();
    if num_txt.is_empty() || !num_txt.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut primera = numero.into_iter().next().unwrap();
    primera.texto = num_txt;
    Some((titulo, vec![primera]))
}

/// (v0.37) Parte una fila de índice que venía como una sola celda
/// combinada (título + puntos + número en línea) en dos celdas
/// (título | número). Solo para tablas de ≥2 columnas y filas de
/// una sola celda con grid_span = nº de columnas. None si no es
/// una entrada de índice.
fn partir_fila_indice(fila: &[Celda], ncols: usize) -> Option<Vec<Celda>> {
    if ncols < 2 || fila.len() != 1 {
        return None;
    }
    let celda = &fila[0];
    if celda.grid_span as usize != ncols || celda.lineas.len() != 1 {
        return None;
    }
    let (titulo, numero) = partir_linea_indice(&celda.lineas[0])?;
    let mut c_titulo = celda.clone();
    c_titulo.grid_span = (ncols - 1) as u32;
    c_titulo.lineas = vec![titulo];
    c_titulo.lineas_x = Vec::new();
    c_titulo.lineas_y = Vec::new();
    c_titulo.fin_x = 0.0;
    let mut c_numero = celda.clone();
    c_numero.grid_span = 1;
    c_numero.lineas = vec![numero];
    c_numero.lineas_x = Vec::new();
    c_numero.lineas_y = Vec::new();
    c_numero.fin_x = 0.0;
    // El número va centrado como en las demás filas del índice.
    c_numero.centrado = true;
    c_numero.alineacion = AlineacionCelda::Izquierda;
    Some(vec![c_titulo, c_numero])
}

/// Ajuste celda↔texto (v0.43, punto 5): una celda cuya palabra más
/// larga no cabe en su ancho sale con el texto apilado letra por
/// letra (la boleta de primaria: el título en una celda de 28.3 pt
/// que necesita ~150 pt de línea y ~57 pt su palabra más larga).
/// Se mide la palabra más larga de cada celda con el vano medido de
/// su renglón en el PDF (lineas_x) y un 10% de margen; si no cabe,
/// se ensancha su columna quitando ancho a las columnas con holgura
/// (el ancho total no cambia); si aun así no cabe, la tabla sale con
/// tblLayout auto en vez de fixed, nunca con un desbordamiento
/// conocido. No toca las tablas numéricas alineadas salvo
/// desbordamiento real (palabra más larga > celda). Devuelve
/// (anchos ajustados, layout_auto).
fn ajustar_ancho_celdas(
    anchos_pt: &[f32],
    titulo: &Option<Vec<Celda>>,
    encabezado: &Option<Vec<Celda>>,
    filas: &[Vec<Celda>],
    sangria_pt: f32,
    ancho_util_max_pt: f32,
) -> (Vec<f32>, bool, f32, Vec<f32>) {
    let ncols = anchos_pt.len();
    if ncols == 0 {
        return (anchos_pt.to_vec(), false, sangria_pt, Vec::new());
    }
    // Palabra más larga de una celda (pt, con margen de seguridad):
    // se estima por su parte proporcional del vano medido del
    // renglón (el vano es medido del PDF, no estimado; la proporción
    // por caracteres solo reparte ese vano entre las palabras del
    // renglón). El margen es 1.35×, no 1.10×, cuando la fuente NO es
    // básica: la fuente sustituta que usa Word/teléfono en lugar de
    // la del PDF (NotoSans no está en el teléfono) es más ancha que
    // la del PDF, y con 1.10× el «EDUCATIVO» de la boleta se partía
    // a mitad de palabra en el render (la celda medía 71 pt y la
    // palabra necesitaba más de 71 en la sustituta). Para las
    // familias BÁSICAS (Arial, Consolas, Calibri, Times...), que
    // Word y el teléfono tienen o sustituyen por una métricamente
    // compatible, basta 1.10×: con 1.35× para todas, el encabezado
    // «EXPEDIENTE» del padrón (98,5 pt en Arial) pedía 133 pt y
    // robaba 13 pt a la columna de nombres aunque su borde dibujado
    // mide 119,6 pt. Una corrida sintética (sin fuente) es
    // conservadora: 1.35×.
    fn factor_margen(celda: &Celda) -> f32 {
        let mut hay = false;
        for linea in &celda.lineas {
            for c in linea {
                let f = c.fuente.trim().to_lowercase();
                let base = f.split(['-', ',']).next().unwrap_or("").trim();
                let basica = [
                    "arial", "helvetica", "times", "courier", "georgia", "verdana",
                    "trebuchet", "calibri", "cambria", "consolas", "tahoma",
                    "palatino", "garamond", "book antiqua", "century", "comic sans",
                    "impact", "lucida", "noto", "liberation", "carlito", "caladea",
                    "dejavu",
                ]
                .iter()
                .any(|b| base.starts_with(b));
                if !basica {
                    return 1.35;
                }
                hay = true;
            }
        }
        if hay {
            1.10
        } else {
            1.35
        }
    }
    fn palabra_mas_larga(celda: &Celda) -> f32 {
        let mut max = 0.0f32;
        for (k, linea) in celda.lineas.iter().enumerate() {
            let texto: String = linea.iter().map(|c| c.texto.as_str()).collect();
            let n_chars = texto.chars().count();
            if n_chars == 0 {
                continue;
            }
            let Some((x0, x1)) = celda.lineas_x.get(k) else {
                continue;
            };
            let vano = (x1 - x0).max(0.0);
            if vano <= 0.0 {
                continue;
            }
            for palabra in texto.split_whitespace() {
                let n_pal = palabra.chars().count();
                if n_pal == 0 {
                    continue;
                }
                let ancho = vano * (n_pal as f32 / n_chars as f32);
                if ancho > max {
                    max = ancho;
                }
            }
        }
        max * factor_margen(celda)
    }
    // Vano de renglón más ancho de una celda (pt, medido del PDF):
    // el mayor (x1 - x0) de sus lineas_x. Un renglón envuelto ya
    // llena su celda y su vano es el ancho de la celda; un vano
    // mayor que la celda es texto que rebasa su caja.
    fn vano_linea_mas_ancha(celda: &Celda) -> f32 {
        celda
            .lineas_x
            .iter()
            .map(|(x0, x1)| (x1 - x0).max(0.0))
            .fold(0.0f32, f32::max)
    }
    // Necesidad por columna (la mayor de sus celdas de span 1), pisos
    // de donante y vanos (celdas con grid_span > 1: su vano entero).
    let mut neces_col = vec![0.0f32; ncols];
    let mut piso1_col = vec![0.0f32; ncols];
    let mut vanos: Vec<(usize, usize, f32)> = Vec::new();
    let mut todas: Vec<&Vec<Celda>> = Vec::new();
    if let Some(t) = titulo {
        todas.push(t);
    }
    if let Some(e) = encabezado {
        todas.push(e);
    }
    for f in filas {
        todas.push(f);
    }
    for fila in &todas {
        let mut col = 0usize;
        for celda in fila.iter() {
            let span = celda.grid_span.max(1) as usize;
            if col + span > ncols {
                break;
            }
            let palabra = palabra_mas_larga(celda);
            if span == 1 {
                let vano = vano_linea_mas_ancha(celda);
                // Necesidad por renglón (v0.43, punto D): la palabra
                // más larga no basta cuando el renglón entero rebasa
                // la celda — el título de la boleta cabe palabra por
                // palabra pero su renglón mide 147 pt en una celda de
                // 87 pt y se apila letra por letra. Solo cuando el
                // renglón es gravemente más ancho que la celda
                // (1.5×): un renglón que llena su celda no pide más
                // ancho (su vano es el ancho de la celda y pedir
                // 1.35× haría crecer todas las tablas).
                let linea = if vano > 1.5 * anchos_pt[col] {
                    vano * factor_margen(celda)
                } else {
                    0.0
                };
                if palabra > neces_col[col] {
                    neces_col[col] = palabra;
                }
                if linea > neces_col[col] {
                    neces_col[col] = linea;
                }
                // Piso de donante: la columna que cede ancho no debe
                // quedarse por debajo de lo que su propio texto
                // necesita en fuente sustituta (el margen de su
                // fuente): sin esto la columna donante se quedaba más
                // estrecha que su renglón y se partía. No hay segunda
                // ronda con el ancho medido (1.0×): ese piso no es
                // seguro en la sustituta y partiría el renglón donante.
                let p1 = palabra.max(vano * factor_margen(celda));
                if p1 > piso1_col[col] {
                    piso1_col[col] = p1;
                }
            } else {
                vanos.push((col, span, palabra));
            }
            col += span;
        }
    }
    let mut anchos = anchos_pt.to_vec();
    // Redistribución: la donante conserva su renglón en fuente
    // sustituta (piso 1); el total no cambia.
    let redistribuir = |anchos: &mut Vec<f32>, pisos: &[f32]| {
        for _ in 0..(ncols * 2 + 4) {
            let mut peor: Option<(usize, f32)> = None;
            for c in 0..ncols {
                let deficit = neces_col[c] - anchos[c];
                if deficit > 0.5 && peor.map_or(true, |(_, d0)| deficit > d0) {
                    peor = Some((c, deficit));
                }
            }
            let Some((c_nec, deficit)) = peor else {
                break;
            };
            let mut donante: Option<(usize, f32)> = None;
            for c in 0..ncols {
                if c == c_nec {
                    continue;
                }
                let holgura = anchos[c] - pisos[c];
                if holgura > 0.5 && donante.map_or(true, |(_, h0)| holgura > h0) {
                    donante = Some((c, holgura));
                }
            }
            let Some((c_don, holgura)) = donante else {
                break;
            };
            let mueve = deficit.min(holgura);
            if mueve <= 0.5 {
                break;
            }
            anchos[c_nec] += mueve;
            anchos[c_don] -= mueve;
        }
    };
    redistribuir(&mut anchos, &piso1_col);
    // Crecimiento (v0.43, punto D): lo que la redistribución no cubre
    // se toma del hueco que queda a la DERECHA de la tabla hasta el
    // ancho útil, creciendo la tabla en vez de dejarla fixed con
    // desbordamiento conocido. La sangría NO se mueve en el ajuste
    // (la tabla no cambia de sitio por el escritor); lo que queda
    // sin cubrir sale con tblLayout auto (último recurso). Nota: el
    // comparador (VERA) topa la sangría a (útil − total), así que una
    // tabla muy crecida puede acabar corrida a la izquierda y su
    // celda derecha sobre un elemento anclado (en la boleta, la
    // tabla del título crece y su tercera celda se acerca al círculo
    // guinda del logotipo: el original ya lo roza por 9 pt y la
    // versión crecida lo tapa algo más; el arreglo de fondo —que la
    // detección devuelva el título centrado y apilado como en el PDF—
    // es trabajo de v0.44, no de anchos).
    let total_antes: f32 = anchos.iter().sum();
    {
        let tope_total = (ancho_util_max_pt - sangria_pt).max(total_antes);
        let mut hueco = (tope_total - total_antes).max(0.0);
        while hueco > 0.5 {
            let mut peor: Option<(usize, f32)> = None;
            for c in 0..ncols {
                let deficit = neces_col[c] - anchos[c];
                if deficit > 0.5 && peor.map_or(true, |(_, d0)| deficit > d0) {
                    peor = Some((c, deficit));
                }
            }
            let Some((c_nec, deficit)) = peor else {
                break;
            };
            let crece = deficit.min(hueco);
            anchos[c_nec] += crece;
            hueco -= crece;
        }
    }
    let sangria_nueva = sangria_pt;
    // ¿Sigue habiendo desbordamiento (palabra más larga > vano)?
    let mut auto_layout = false;
    for c in 0..ncols {
        if neces_col[c] > anchos[c] + 0.5 {
            auto_layout = true;
        }
    }
    for (col_ini, span, neces) in &vanos {
        let vano: f32 = anchos[*col_ini..(*col_ini + *span).min(ncols)]
            .iter()
            .sum();
        if *neces > vano + 0.5 {
            auto_layout = true;
        }
    }
    (anchos, auto_layout, sangria_nueva, neces_col)
}

fn xml_tabla(
    anchos_pt: &[f32],
    titulo: &Option<Vec<Celda>>,
    encabezado: &Option<Vec<Celda>>,
    filas: &[Vec<Celda>],
    con_bordes: bool,
    bordes_medidos: Option<BordesMedidos>,
    relleno_vertical_pt: f32,
    medidas_fila: &[(f32, u32, f32)],
    // Sangría izquierda de la tabla (v0.41): puntos que la tabla se
    // desplaza a la derecha del margen (w:tblInd). La fija el
    // comparador desde el borde izquierdo medido del PDF; 0.0 = al
    // margen (el comportamiento de siempre).
    sangria_pt: f32,
    ctx: &Ctx,
) -> String {
    // (v0.31) Una tabla más ancha que el área de texto se escala para
    // que quepa dentro de los márgenes (en el original la tabla abarca
    // el ancho útil; sin esto, con márgenes medidos, la tabla de
    // calificaciones (573 pt) se salía 33 pt del área de 540 pt).
    let anchos_pt: Vec<f32> = {
        let total: f32 = anchos_pt.iter().sum();
        if total > ctx.ancho_util_max_pt && total > 0.0 {
            let f = ctx.ancho_util_max_pt / total;
            anchos_pt.iter().map(|a| a * f).collect()
        } else {
            anchos_pt.to_vec()
        }
    };
    // (v0.43, punto 5) Ajuste celda↔texto: una celda cuya palabra más
    // larga no cabe se ensancha con holgura de otras columnas, y si
    // aun así no cabe la tabla sale con tblLayout auto (nunca fixed
    // con desbordamiento conocido). (v0.43, punto D) Además la
    // necesidad por renglón entero (no solo por palabra) y el
    // crecimiento de la tabla hacia su hueco derecho, sin mover la
    // sangría en el ajuste; `necesidades` protege a las columnas
    // ensanchadas del ensanchado de números de abajo.
    let (anchos_pt, layout_auto, sangria_pt, necesidades) = ajustar_ancho_celdas(
        &anchos_pt,
        titulo,
        encabezado,
        filas,
        sangria_pt,
        ctx.ancho_util_max_pt,
    );
    let anchos_dxa: Vec<i32> = anchos_pt
        .iter()
        .map(|a| (a * 20.0).round() as i32)
        .collect();
    // (v0.37) Filas de índice que venían como una sola celda
    // combinada (título + puntos + número): se parten en dos
    // celdas (título | número) para que el número no caiga bajo
    // el título al envolverse el renglón.
    let ncols = anchos_dxa.len();
    let filas_ajustadas: Vec<Vec<Celda>> = filas
        .iter()
        .map(|fila| partir_fila_indice(fila, ncols).unwrap_or_else(|| fila.clone()))
        .collect();
    // (v0.37) Columnas de números de página: si la columna es más
    // estrecha que su número más ancho, se ensancha a costa de la
    // columna más ancha (el título). Sin esto, "17" se partía en
    // "1"+"7" porque no cabía en la celda.
    let mut anchos_dxa = anchos_dxa;
    if ncols >= 2 {
        for j in 0..ncols {
            let mut celdas_col: Vec<&Celda> = Vec::new();
            if let Some(enc) = encabezado {
                if enc.len() == ncols {
                    if let Some(c) = enc.get(j) {
                        if c.grid_span == 1 {
                            celdas_col.push(c);
                        }
                    }
                }
            }
            for fila in &filas_ajustadas {
                if fila.len() == ncols {
                    if let Some(c) = fila.get(j) {
                        if c.grid_span == 1 {
                            celdas_col.push(c);
                        }
                    }
                }
            }
            if let Some(necesario) = ancho_columna_numero_dxa(&celdas_col) {
                if anchos_dxa[j] < necesario {
                    if let Some((k, _)) = anchos_dxa
                        .iter()
                        .enumerate()
                        .filter(|(k, _)| *k != j)
                        .filter(|(k, _)| {
                            // (v0.43, punto D) La donante conserva su
                            // necesidad: no se le quita ancho por
                            // debajo de lo que su propio texto pide
                            // (antes, la columna más ancha —el título
                            // recién ensanchado— perdía lo ganado).
                            anchos_dxa[*k] > (necesidades[*k] * 20.0).round() as i32
                        })
                        .max_by_key(|(_, a)| **a)
                    {
                        let piso_dxa = (necesidades[k] * 20.0).round() as i32;
                        let puede = (anchos_dxa[k] - 1000)
                            .max(0)
                            .min((anchos_dxa[k] - piso_dxa).max(0));
                        let dar = (necesario - anchos_dxa[j]).min(puede);
                        if dar > 0 {
                            anchos_dxa[k] -= dar;
                            anchos_dxa[j] += dar;
                        }
                    }
                }
            }
        }
    }
    let total: i32 = anchos_dxa.iter().sum();
    let mut s = String::new();
    s.push_str("<w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/>");
    s.push_str(&format!("<w:tblW w:w=\"{}\" w:type=\"dxa\"/>", total));
    // (v0.41) Sangría de tabla del comparador: la tabla del PDF no
    // empezaba en el margen y el Word la ponía ahí; con tblInd
    // empieza donde empezaba en el PDF. Solo si cabe: la sangría
    // ya viene topada al ancho útil desde el comparador.
    if sangria_pt > 0.5 {
        s.push_str(&format!(
            "<w:tblInd w:w=\"{}\" w:type=\"dxa\"/>",
            (sangria_pt * 20.0).round() as i32
        ));
    }
    // Márgenes de celda en cero: los anchos de columna ya se calcularon
    // con las métricas reales del PDF (incluido el respiro entre
    // columnas); con los márgenes predeterminados de Word (5.4 pt por
    // lado) el texto útil se encogía ~11 pt por columna y se partía en
    // más renglones que en el original.
    // (v0.43, punto 10) El tblCellMar va DESPUÉS de tblBorders y
    // tblLayout (su sitio en CT_TblPr); en v0.42 iba antes que los
    // bordes y el archivo no era válido según el esquema.
    if con_bordes {
        // (v0.92, R141) La rejilla sale con el color y el grosor
        // MEDIDOS del PDF (dominante por orientación): antes salía
        // siempre gris BFBFBF sz=4 aunque el PDF trajera la rejilla
        // negra de 1 pt o azul de 2,25 pt, porque el color y el
        // grosor medidos nunca llegaban al escritor. w:sz va en
        // octavos de punto. Una orientación sin rejilla dibujada
        // (booktabs: solo horizontales) sale none en esa
        // orientación; el gris de siempre queda solo para la tabla
        // con rejilla geométrica pero sin color medido.
        let borde_xml = |nombre: &str, borde: Option<BordeMedido>| -> String {
            match borde {
                Some(b) => format!(
                    "<w:{nombre} w:val=\"single\" w:sz=\"{}\" w:space=\"0\" w:color=\"{:02X}{:02X}{:02X}\"/>",
                    (b.grosor_pt * 8.0).round().clamp(2.0, 48.0) as i32,
                    b.color.0,
                    b.color.1,
                    b.color.2
                ),
                None => format!(
                    "<w:{nombre} w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/>"
                ),
            }
        };
        match bordes_medidos {
            Some(m) => {
                s.push_str("<w:tblBorders>");
                s.push_str(&borde_xml("top", m.horizontal));
                s.push_str(&borde_xml("left", m.vertical));
                s.push_str(&borde_xml("bottom", m.horizontal));
                s.push_str(&borde_xml("right", m.vertical));
                s.push_str(&borde_xml("insideH", m.horizontal));
                s.push_str(&borde_xml("insideV", m.vertical));
                s.push_str("</w:tblBorders>");
            }
            None => {
                s.push_str("<w:tblBorders><w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"BFBFBF\"/><w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"BFBFBF\"/><w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"BFBFBF\"/><w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"BFBFBF\"/><w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"BFBFBF\"/><w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"BFBFBF\"/></w:tblBorders>");
            }
        }
    } else {
        // Tabla sin bordes dibujados en el PDF (p. ej. firmas): sin
        // rejilla, aunque el estilo sea TableGrid (los bordes
        // explícitos mandan sobre el estilo).
        s.push_str("<w:tblBorders><w:top w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/><w:left w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/><w:bottom w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/><w:right w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/><w:insideH w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/><w:insideV w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/></w:tblBorders>");
    }
    s.push_str(&format!(
        "<w:tblLayout w:type=\"{}\"/>",
        if layout_auto { "auto" } else { "fixed" }
    ));
    s.push_str("<w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"0\" w:type=\"dxa\"/><w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"0\" w:type=\"dxa\"/></w:tblCellMar>");
    s.push_str("</w:tblPr><w:tblGrid>");
    for a in &anchos_dxa {
        s.push_str(&format!("<w:gridCol w:w=\"{}\"/>", a));
    }
    s.push_str("</w:tblGrid>");
    // Relleno vertical medido de la tabla, mitad arriba y mitad
    // abajo de cada celda (en dxa; 0 = sin relleno).
    let tc_tb_dxa = ((relleno_vertical_pt / 2.0) * 20.0).round() as i32;
    // Altura estimada de cada fila de datos (v0.20): las medidas van
    // en paralelo a filas_lineas, así que si hay encabezado la fila
    // de datos i es la medida i+1. Sin medida, 0.0 (corta: conserva
    // el cantSplit de antes en tablas con bordes).
    let desp = if encabezado.is_some() { 1 } else { 0 };
    let alto_fila = |i: usize| -> f32 {
        medidas_fila
            .get(i + desp)
            .map(|(_, n, tam)| (*n as f32) * tam * 1.3)
            .unwrap_or(0.0)
    };
    // Fila de título combinada: primera fila de la tabla, sin
    // repetirse como encabezado y manteniéndose con la fila siguiente.
    if let Some(tit) = titulo {
        s.push_str(&xml_fila(tit, &anchos_dxa, ctx, false, true, tc_tb_dxa, con_bordes, 0.0));
    }
    if let Some(enc) = encabezado {
        s.push_str(&xml_fila(enc, &anchos_dxa, ctx, true, true, tc_tb_dxa, con_bordes, 0.0));
    }
    for (i, fila) in filas_ajustadas.iter().enumerate() {
        s.push_str(&xml_fila(fila, &anchos_dxa, ctx, false, false, tc_tb_dxa, con_bordes, alto_fila(i)));
    }
    s.push_str("</w:tbl>");
    s
}

/// (v0.37) Formato que debe heredar el número de un título: el de
/// su corrida dominante (la de más texto). Devuelve (color RRGGBB o
/// None, tamaño en medios puntos, fuente). None si el párrafo no
/// tiene corridas con texto.
fn formato_numero_titulo(corridas: &[Corrida]) -> Option<(Option<String>, u32, String)> {
    let dom = corridas
        .iter()
        .filter(|c| !c.texto.trim().is_empty())
        .max_by_key(|c| c.texto.chars().count())?;
    let color = dom
        .color
        .map(|(r, g, b)| format!("{:02X}{:02X}{:02X}", r, g, b));
    let sz = (dom.tamano * 2.0).round().max(1.0) as u32;
    Some((color, sz, dom.fuente.clone()))
}

/// Un nivel de una lista abstracta (viñeta o decimal).
/// `formato` (v0.37) es el rPr que hereda el número cuando la lista
/// es solo de títulos: color, tamaño y fuente del título. None =
/// el nivel sin rPr (comportamiento anterior).
fn xml_nivel_lista(
    ilvl: u32,
    es_numerada: bool,
    formato: Option<&(Option<String>, u32, String)>,
    // (v0.94, R149) Viñeta medida de este nivel; None = ciclo
    // •/o/▪ de siempre.
    marca_medida: Option<char>,
) -> String {
    let indent = 720 + 360 * ilvl as i32;
    let (num_fmt, texto_nivel, fuente) = if es_numerada {
        // (v0.60, R13) Texto compuesto por nivel: ilvl 0 → "%1.",
        // ilvl 1 → "%1.%2.", ilvl 2 → "%1.%2.%3." — Word muestra el
        // contador del nivel con los de sus padres (1.1, 1.2.3) y
        // reinicia los contadores hondos al cambiar el padre.
        let compuesto = (1..=ilvl + 1)
            .map(|n| format!("%{n}"))
            .collect::<Vec<_>>()
            .join(".")
            + ".";
        ("decimal", compuesto, String::new())
    } else {
        let marca_defecto = match ilvl % 3 {
            0 => "•",
            1 => "o",
            _ => "▪",
        };
        let marca = marca_medida
            .map(|c| c.to_string())
            .unwrap_or_else(|| marca_defecto.to_string());
        let marca = marca.as_str();
        // (v0.42) La viñeta es un carácter Unicode ordinario (• U+2022,
        // ▪ U+25AA) y se escribe SIN fuente Symbol: Symbol no contiene
        // esos caracteres (su punto vive en su código propio F0B7) y la
        // viñeta salía mal o ausente. Sin rPr la viñeta hereda la fuente
        // del párrafo de la lista — una fuente que el documento ya usa y
        // que sí tiene el carácter — en vez de depender de que Symbol
        // esté instalada y de su correspondencia de área privada. Vale
        // igual en Word y en LibreOffice.
        ("bullet", marca.to_string(), String::new())
    };
    // (v0.37) El formato del título manda sobre el rPr por defecto
    // (aquí solo se pasa formato en listas numeradas de títulos; las
    // viñetas no llevan rPr desde v0.42).
    let fuente = match formato {
        Some((color, sz, fuente)) => {
            let mut r = String::from("<w:rPr>");
            if !fuente.is_empty() {
                r.push_str(&format!(
                    r#"<w:rFonts w:ascii="{}" w:hAnsi="{}" w:cs="{}"/>"#,
                    esc(fuente),
                    esc(fuente),
                    esc(fuente)
                ));
            }
            if let Some(c) = color {
                r.push_str(&format!(r#"<w:color w:val="{}"/>"#, c));
            }
            r.push_str(&format!(
                r#"<w:sz w:val="{}"/><w:szCs w:val="{}"/>"#,
                sz, sz
            ));
            r.push_str("</w:rPr>");
            r
        }
        None => fuente,
    };
    format!(
        r#"<w:lvl w:ilvl="{ilvl}"><w:start w:val="1"/><w:numFmt w:val="{fmt}"/><w:lvlText w:val="{txt}"/><w:lvlJc w:val="left"/><w:pPr><w:tabs><w:tab w:val="num" w:pos="{ind}"/></w:tabs><w:ind w:left="{ind}" w:hanging="360"/></w:pPr>{fuente}</w:lvl>"#,
        ilvl = ilvl,
        fmt = num_fmt,
        txt = esc(&texto_nivel),
        ind = indent,
        fuente = fuente
    )
}

fn xml_numbering(ctx: &Ctx) -> String {
    let mut s = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
    );
    // (v0.37) Los números de capítulo heredan el formato del título.
    // LibreOffice IGNORA el rPr dentro de un lvlOverride (comprobado
    // de primera mano: "47." salía negro aunque el override llevara
    // 98A7DA/57), pero SÍ aplica el rPr del nivel del abstractNum
    // (comprobado con una copia del docx: al poner el rPr en un
    // abstractNum propio, LO pintó el número azul y a tamaño de
    // título). Por eso cada formato de título distinto tiene su
    // propio abstractNum (copia del 1 numerado, con el rPr en el
    // nivel 0) y los numIds de títulos apuntan a él; el lvlOverride
    // solo lleva el startOverride (el número de capítulo).
    let mut formatos_titulo: Vec<(Option<String>, u32, String)> = Vec::new();
    for (_, color, sz, fuente) in &ctx.num_titulo {
        let f = (color.clone(), *sz, fuente.clone());
        if !formatos_titulo.contains(&f) {
            formatos_titulo.push(f);
        }
    }
    // abstractNumId por formato (2, 3, ...).
    let id_abstract_titulo = |f: &(Option<String>, u32, String)| -> u32 {
        2 + formatos_titulo.iter().position(|x| x == f).unwrap_or(0) as u32
    };
    for (abstract_id, es_numerada) in [(0u32, false), (1u32, true)] {
        s.push_str(&format!(
            r#"<w:abstractNum w:abstractNumId="{}"><w:multiLevelType w:val="hybridMultilevel"/>"#,
            abstract_id
        ));
        for ilvl in 0..9 {
            s.push_str(&xml_nivel_lista(ilvl, es_numerada, None, None));
        }
        s.push_str("</w:abstractNum>");
    }
    for (k, formato) in formatos_titulo.iter().enumerate() {
        let abstract_id = 2 + k as u32;
        s.push_str(&format!(
            r#"<w:abstractNum w:abstractNumId="{}"><w:multiLevelType w:val="hybridMultilevel"/>"#,
            abstract_id
        ));
        for ilvl in 0..9 {
            let f = if ilvl == 0 { Some(formato) } else { None };
            s.push_str(&xml_nivel_lista(ilvl, true, f, None));
        }
        s.push_str("</w:abstractNum>");
    }
    // (v0.94, R149) Cada conjunto distinto de viñetas medidas
    // tiene su abstractNum (tras los de título): el lvlText de
    // cada nivel es el marcador medido en el PDF, no el ciclo
    // •/o/▪. Un conjunto que coincide con el ciclo usa el
    // abstract 0 de siempre.
    let marca_ciclo = |ilvl: usize| match ilvl % 3 {
        0 => '•',
        1 => 'o',
        _ => '▪',
    };
    let es_ciclo = |marcas: &[Option<char>; 9]| {
        marcas
            .iter()
            .enumerate()
            .all(|(i, m)| m.map_or(true, |c| c == marca_ciclo(i)))
    };
    let mut conjuntos_vineta: Vec<[Option<char>; 9]> = Vec::new();
    for (_, marcas) in &ctx.vinetas {
        if !es_ciclo(marcas) && !conjuntos_vineta.contains(marcas) {
            conjuntos_vineta.push(*marcas);
        }
    }
    let base_vineta = 2 + formatos_titulo.len() as u32;
    for (k, marcas) in conjuntos_vineta.iter().enumerate() {
        let abstract_id = base_vineta + k as u32;
        s.push_str(&format!(
            r#"<w:abstractNum w:abstractNumId="{}"><w:multiLevelType w:val="hybridMultilevel"/>"#,
            abstract_id
        ));
        for ilvl in 0..9u32 {
            s.push_str(&xml_nivel_lista(
                ilvl,
                false,
                None,
                marcas[ilvl as usize],
            ));
        }
        s.push_str("</w:abstractNum>");
    }
    let es_vineta = |num_id: u32| {
        num_id == 1 || ctx.vinetas.iter().any(|(id, _)| *id == num_id)
    };
    for (num_id, inicios) in &ctx.num_ids {
        // (v0.37) Formato del número si la lista es solo de títulos
        // (solo en listas numeradas: el numId 1 son viñetas).
        let formato = if es_vineta(*num_id) {
            None
        } else {
            ctx.num_titulo
                .iter()
                .find(|(id, _, _, _)| *id == *num_id)
                .map(|(_, color, sz, fuente)| (color.clone(), *sz, fuente.clone()))
        };
        let abstract_id = match &formato {
            Some(f) => id_abstract_titulo(f),
            None => {
                if es_vineta(*num_id) {
                    // (v0.94, R149) Su conjunto de marcadores, o
                    // el ciclo (abstract 0) si coincide con él.
                    match ctx
                        .vinetas
                        .iter()
                        .find(|(id, _)| *id == *num_id)
                        .map(|(_, marcas)| marcas)
                    {
                        Some(marcas) if !es_ciclo(marcas) => {
                            base_vineta
                                + conjuntos_vineta
                                    .iter()
                                    .position(|m| m == marcas)
                                    .unwrap_or(0) as u32
                        }
                        _ => 0,
                    }
                } else {
                    1
                }
            }
        };
        // Cada lista numerada nueva reinicia en su primer marcador
        // (v0.18): sin startOverride, Word continúa la numeración
        // del numId anterior que comparte el abstractNum. Cada nivel
        // cuyo primer valor no es 1 lleva su propio lvlOverride con
        // el startOverride (v0.60, R13); el lvlOverride lleva SOLO
        // el startOverride: el formato del número vive en el
        // abstractNum del título (v0.37, ver arriba) y un nivel
        // completo en el override lo taparía para LibreOffice.
        // (v0.77, R85) El startOverride va SIEMPRE con el inicio
        // medido, incluido el 1: sin él, un numId nuevo que
        // comparte abstractNum continúa la numeración del anterior
        // en el render (demo: la segunda lista salía 5-6-7 en vez
        // de reiniciar 1-2-3; con startOverride=1 reinicia,
        // medido en WordCraft). None en el nivel 0 = empieza en 1.
        let mut overrides: Vec<(u32, u32)> = inicios
            .iter()
            .enumerate()
            .filter_map(|(n, v)| match v {
                Some(v) if !es_vineta(*num_id) => Some((n as u32, *v)),
                _ => None,
            })
            .collect();
        if !es_vineta(*num_id) && !overrides.iter().any(|(n, _)| *n == 0) {
            overrides.insert(0, (0, 1));
        }
        if !overrides.is_empty() {
            let mut inner = String::new();
            for (ilvl, v) in &overrides {
                inner.push_str(&format!(
                    r#"<w:lvlOverride w:ilvl="{}"><w:startOverride w:val="{}"/></w:lvlOverride>"#,
                    ilvl, v
                ));
            }
            s.push_str(&format!(
                r#"<w:num w:numId="{}"><w:abstractNumId w:val="{}"/>{}</w:num>"#,
                num_id, abstract_id, inner
            ));
        } else {
            s.push_str(&format!(
                r#"<w:num w:numId="{}"><w:abstractNumId w:val="{}"/></w:num>"#,
                num_id, abstract_id
            ));
        }
    }
    s.push_str("</w:numbering>");
    s
}

fn xml_footnotes(doc: &DocumentoSalida, ctx: &Ctx) -> String {
    // (v0.43) Las notas heredan el tamaño del cuerpo en modo limpio.
    let tamano_estilo_pt = if ctx.tamano_cuerpo_pt > 0.0 {
        ctx.tamano_cuerpo_pt
    } else {
        10.0
    };
    let mut s = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
    );
    s.push_str(r##"<w:footnote w:type="separator" w:id="0"><w:p><w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:separator/></w:r></w:p></w:footnote>"##);
    s.push_str(r##"<w:footnote w:type="continuationSeparator" w:id="1"><w:p><w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:continuationSeparator/></w:r></w:p></w:footnote>"##);
    for (i, nota) in doc.notas_pie.iter().enumerate() {
        let id = i + 2;
        s.push_str(&format!(r#"<w:footnote w:id="{}"><w:p>"#, id));
        // Marca de la nota (el número lo pone Word).
        s.push_str(&format!(
            r#"<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteRef/></w:r>"#
        ));
        for c in nota {
            s.push_str(&xml_corrida(
                c,
                doc.idioma.as_deref().unwrap_or("es-MX"),
                ctx,
                tamano_estilo_pt,
            ));
        }
        s.push_str("</w:p></w:footnote>");
    }
    s.push_str("</w:footnotes>");
    s
}

/// Encabezado de una sección: sus imágenes de fondo ancladas detrás
/// del texto, cada una en su posición y tamaño de la página. Las
/// relaciones de las imágenes son locales a este encabezado
/// (headerN.xml.rels): rId1, rId2, ... en el orden de `fondos`.
/// Encabezado de sección: los párrafos de texto del encabezado
/// repetido (v0.56, `texto`, vacío si no hay) y el párrafo con los
/// fondos (imágenes de membrete). El texto va primero: es el
/// contenido del encabezado; los fondos van detrás, anclados.
fn xml_header(fondos: &[&Fondo], texto: &str) -> String {
    let mut s = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
    );
    s.push_str(texto);
    if !fondos.is_empty() {
        // (v0.77, R80) Portador mínimo de 1 pt: sin pPr heredaba el
        // after=120 del Normal y una línea de ~13 pt; como la
        // distancia del header igualaba el margen superior, ese
        // párrafo empujaba todo el cuerpo ~19 pt hacia abajo
        // (cabecera +18 pt, título +27 pt con el antes del estilo).
        s.push_str("<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"20\" w:lineRule=\"exact\"/><w:rPr><w:sz w:val=\"2\"/></w:rPr></w:pPr>");
        let mut id_dibujo = 1u32;
        for (i, fondo) in fondos.iter().enumerate() {
            let rel = format!("rId{}", i + 1);
            s.push_str("<w:r>");
            s.push_str(&xml_dibujo_anclado(
                &rel,
                fondo.x_pt,
                fondo.y_pt,
                fondo.ancho_pt,
                fondo.alto_pt,
                id_dibujo,
            ));
            id_dibujo += 1;
            s.push_str("</w:r>");
        }
        s.push_str("</w:p>");
    }
    s.push_str("</w:hdr>");
    s
}

/// Relaciones de un encabezado de sección: una por cada imagen de
/// fondo que lleva (rId1, rId2, ... en el orden de `fondos`).
fn xml_header_rels(fondos: &[&Fondo], doc: &DocumentoSalida) -> String {
    let mut s = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    for (i, fondo) in fondos.iter().enumerate() {
        let medio = &doc.medios[fondo.medio];
        let ext = match medio.formato {
            FormatoImagen::Jpeg => "jpg",
            FormatoImagen::Png => "png",
        };
        s.push_str(&format!(
            r#"<Relationship Id="rId{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image{}.{}"/>"#,
            i + 1,
            fondo.medio,
            ext
        ));
    }
    s.push_str("</Relationships>");
    s
}

/// Encabezado vacío de primera página (para la portada).
fn xml_header_vacio() -> String {
    String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr></w:p></w:hdr>"#,
    )
}

/// Pie con el número de página como campo PAGE real (v0.11): el
/// prefijo y el sufijo del pie del PDF alrededor del campo, con su
/// alineación. El valor en caché es el número de la primera página
/// que lleva este pie (2 si hay portada, 1 si no).
/// Referencias de pie de la sección (v0.31): el pie por defecto
/// (páginas impares) y, si el folio alterna por paridad, el pie par.
fn xml_footer_refs(ctx: &Ctx) -> String {
    let mut s = String::new();
    if let Some(r) = &ctx.rel_footer {
        s.push_str(&format!(
            r#"<w:footerReference w:type="default" r:id="{}"/>"#,
            r
        ));
    }
    if let Some(r) = &ctx.rel_footer_par {
        s.push_str(&format!(
            r#"<w:footerReference w:type="even" r:id="{}"/>"#,
            r
        ));
    }
    s
}

/// Pie con campo PAGE: (prefijo, sufijo, alineación) y el valor
/// inicial en caché del campo (la primera página que usa este pie).
fn xml_footer_con(prefijo: &str, sufijo: &str, alineacion: &str, pagina_inicial: &str) -> String {
    // (v0.43, punto 10) El pPr sale por el constructor, como el
    // resto de emisores: un solo hijo (jc) no puede salir de orden,
    // pero ningún emisor concatena ya el pPr a mano. La salida es
    // byte-idéntica a la anterior (`<w:pPr><w:jc .../></w:pPr>`).
    let ppr = PPr::new()
        .con("w:jc", format!("<w:jc w:val=\"{}\"/>", alineacion))
        .a_xml();
    let mut s = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p>"#,
    );
    s.push_str(&ppr);
    if !prefijo.is_empty() {
        s.push_str(&format!(
            "<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>",
            esc(prefijo)
        ));
    }
    s.push_str("<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>");
    s.push_str("<w:r><w:instrText xml:space=\"preserve\"> PAGE </w:instrText></w:r>");
    s.push_str("<w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>");
    s.push_str(&format!("<w:r><w:t>{}</w:t></w:r>", pagina_inicial));
    s.push_str("<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>");
    if !sufijo.is_empty() {
        s.push_str(&format!(
            "<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>",
            esc(sufijo)
        ));
    }
    s.push_str("</w:p></w:ftr>");
    s
}

fn xml_footer(doc: &DocumentoSalida, ctx: &Ctx) -> String {
    // (v0.56, P0) Si hay pie repetido detectado, manda sobre el
    // folio suelto: el pie es el bloque completo con su campo PAGE.
    if !doc.pie_repetido.is_empty() {
        return xml_footer_repetido(doc, false, ctx);
    }
    let (prefijo, sufijo, alineacion) = doc
        .pie_numero
        .as_ref()
        .map(|(p, s, a)| (p.as_str(), s.as_str(), a.as_str()))
        .unwrap_or(("", "", "center"));
    let pagina_inicial = if tiene_portada(doc) { "2" } else { "1" };
    xml_footer_con(prefijo, sufijo, alineacion, pagina_inicial)
}

/// Pie de las páginas pares (v0.31): el folio de las páginas pares
/// cuando alterna por paridad. Su primera página par es la 2 (con o
/// sin portada: la portada es la 1 y el cuerpo empieza en la 2).
fn xml_footer_par(doc: &DocumentoSalida, ctx: &Ctx) -> String {
    // (v0.56, P0) Pie par del pie repetido que alterna de lado.
    if !doc.pie_repetido.is_empty()
        && doc.pie_repetido.iter().any(|s| s.alineacion_par.is_some())
    {
        return xml_footer_repetido(doc, true, ctx);
    }
    let (prefijo, sufijo, alineacion) = doc
        .pie_numero_par
        .as_ref()
        .map(|(_, (p, s, a))| (p.as_str(), s.as_str(), a.as_str()))
        .unwrap_or(("", "", "center"));
    xml_footer_con(prefijo, sufijo, alineacion, "2")
}

/// Párrafo de un bloque repetido (v0.56): una línea del encabezado
/// o pie con sus corridas de texto y sus campos PAGE/NUMPAGES.
/// `pagina_inicial` es el valor en caché del campo PAGE (la primera
/// página que usa esta parte); `total` es el valor en caché de
/// NUMPAGES. El tamaño del estilo es el de la primera corrida: en
/// modo limpio las corridas de ese tamaño heredan el estilo.
/// Espaciado explícito de un párrafo de encabezado/pie repetido
/// (v0.56): antes 0, después 0 y altura de línea exacta de 1,2× el
/// tamaño mayor del texto. Sin él, el párrafo hereda el
/// `w:spacing w:after="120"` del Normal (y del pPrDefault) y el pie
/// mide 6 pt más que su texto: en LibreOffice ese exceso recorta el
/// cuerpo en cada página (la primaria pasaba de 15 a 21 páginas; con
/// el espaciado explícito, 16). Sin texto (segmento de solo campos)
/// se usa la línea automática con el mismo antes/después 0.
fn espaciado_repetido(tamano_max_pt: f32) -> String {
    if tamano_max_pt > 0.0 {
        let linea = (tamano_max_pt * 1.2 * 20.0).round() as u32;
        format!(
            "<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"{}\" w:lineRule=\"exact\"/>",
            linea.max(24)
        )
    } else {
        // (v0.77, R80) Párrafo vacío de header/footer de primera
        // página: 1 pt exacto, no una línea sencilla que recorta
        // el cuerpo.
        "<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"20\" w:lineRule=\"exact\"/>".to_string()
    }
}

fn xml_parrafo_repetido(
    seg: &SegmentoRepetido,
    alineacion: &str,
    pagina_inicial: &str,
    total: u32,
    ctx: &Ctx,
) -> String {
    let primera_texto = seg.partes.iter().find_map(|p| {
        if let ParteRepetida::Texto(c) = p {
            Some(c)
        } else {
            None
        }
    });
    let tamano = primera_texto.map(|c| c.tamano).unwrap_or(0.0);
    // La altura de línea exacta se mide con el tamaño mayor: si un
    // campo PAGE/NUMPAGES hereda el tamaño del documento (mayor que
    // el texto del pie) y la línea es exacta, Word lo recorta.
    let tamano_max = seg
        .partes
        .iter()
        .filter_map(|p| {
            if let ParteRepetida::Texto(c) = p {
                Some(c.tamano)
            } else {
                None
            }
        })
        .fold(0.0f32, f32::max);
    // Las corridas de campo llevan la fuente, el tamaño y el color
    // del texto que las rodea: sin rPr heredan el tamaño del
    // documento y el número se ve más grande que el pie (el Chromium:
    // texto 6 pt, número a 11 pt).
    let rpr_campo = match primera_texto {
        Some(c) => {
            let sz = (c.tamano * 2.0).round() as u32;
            let color = c
                .color
                .map(|(r, g, b)| format!("<w:color w:val=\"{:02X}{:02X}{:02X}\"/>", r, g, b))
                .unwrap_or_default();
            format!(
                "<w:rPr><w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:cs=\"{f}\"/>{color}<w:sz w:val=\"{sz}\"/><w:szCs w:val=\"{sz}\"/></w:rPr>",
                f = c.fuente,
                color = color,
                sz = sz,
            )
        }
        None => String::new(),
    };
    let ppr = PPr::new()
        .con("w:jc", format!("<w:jc w:val=\"{}\"/>", alineacion))
        .con("w:spacing", espaciado_repetido(tamano_max))
        .a_xml();
    let mut s = String::from("<w:p>");
    s.push_str(&ppr);
    for parte in &seg.partes {
        match parte {
            ParteRepetida::Texto(c) => {
                s.push_str(&xml_corrida(c, &ctx.idioma, ctx, tamano));
            }
            ParteRepetida::Pagina => {
                s.push_str(&format!("<w:r>{}<w:fldChar w:fldCharType=\"begin\"/></w:r>", rpr_campo));
                s.push_str(&format!("<w:r>{}<w:instrText xml:space=\"preserve\"> PAGE </w:instrText></w:r>", rpr_campo));
                s.push_str(&format!("<w:r>{}<w:fldChar w:fldCharType=\"separate\"/></w:r>", rpr_campo));
                s.push_str(&format!("<w:r>{}<w:t>{}</w:t></w:r>", rpr_campo, pagina_inicial));
                s.push_str(&format!("<w:r>{}<w:fldChar w:fldCharType=\"end\"/></w:r>", rpr_campo));
            }
            ParteRepetida::TotalPaginas => {
                s.push_str(&format!("<w:r>{}<w:fldChar w:fldCharType=\"begin\"/></w:r>", rpr_campo));
                s.push_str(&format!("<w:r>{}<w:instrText xml:space=\"preserve\"> NUMPAGES </w:instrText></w:r>", rpr_campo));
                s.push_str(&format!("<w:r>{}<w:fldChar w:fldCharType=\"separate\"/></w:r>", rpr_campo));
                s.push_str(&format!("<w:r>{}<w:t>{}</w:t></w:r>", rpr_campo, total));
                s.push_str(&format!("<w:r>{}<w:fldChar w:fldCharType=\"end\"/></w:r>", rpr_campo));
            }
        }
    }
    s.push_str("</w:p>");
    s
}

/// Pie con los bloques repetidos detectados (v0.56): un párrafo
/// por línea, con el número como campo PAGE/NUMPAGES. `par` = pie
/// de las páginas pares (alineación de paridad). El valor en caché
/// del campo PAGE es la primera página que usa este pie: 2 si hay
/// portada o si el bloque falta en la página 1, 1 si no.
fn xml_footer_repetido(doc: &DocumentoSalida, par: bool, ctx: &Ctx) -> String {
    let pagina_inicial = if par {
        "2"
    } else if tiene_portada(doc) || doc.primera_sin_repetido {
        "2"
    } else {
        "1"
    };
    let mut s = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
    );
    for seg in &doc.pie_repetido {
        let alineacion = if par {
            seg.alineacion_par.as_deref().unwrap_or(&seg.alineacion)
        } else {
            &seg.alineacion
        };
        s.push_str(&xml_parrafo_repetido(
            seg,
            alineacion,
            pagina_inicial,
            doc.total_paginas,
            ctx,
        ));
    }
    s.push_str("</w:ftr>");
    s
}

/// Párrafos de texto de un encabezado repetido (v0.56): una línea
/// por segmento. Vacío si no hay encabezado repetido.
fn xml_parrafos_encabezado(doc: &DocumentoSalida, ctx: &Ctx) -> String {
    let pagina_inicial = if tiene_portada(doc) || doc.primera_sin_repetido {
        "2"
    } else {
        "1"
    };
    let mut s = String::new();
    for seg in &doc.encabezado_repetido {
        s.push_str(&xml_parrafo_repetido(
            seg,
            &seg.alineacion,
            pagina_inicial,
            doc.total_paginas,
            ctx,
        ));
    }
    s
}

/// Encabezado de primera página (v0.56): los bloques repetidos que
/// sí están en la página 1 (o vacío, como antes, si no hay ninguno:
/// portada sin membrete).
fn xml_header_primera(doc: &DocumentoSalida, ctx: &Ctx) -> String {
    let mut s = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
    );
    let mut hay = false;
    for seg in &doc.encabezado_repetido {
        if seg.en_primera {
            s.push_str(&xml_parrafo_repetido(
                seg,
                &seg.alineacion,
                "1",
                doc.total_paginas,
                ctx,
            ));
            hay = true;
        }
    }
    if !hay {
        // Párrafo vacío con el mismo espaciado explícito que el
        // repetido: sin él hereda el after=120 del Normal y el pie
        // vacío de primera página también recorta el cuerpo.
        s.push_str("<w:p><w:pPr>");
        s.push_str(&espaciado_repetido(0.0));
        s.push_str("</w:pPr></w:p>");
    }
    s.push_str("</w:hdr>");
    s
}

/// Pie de primera página (v0.56): igual que el encabezado de
/// primera página, para los pies repetidos.
fn xml_footer_primera(doc: &DocumentoSalida, ctx: &Ctx) -> String {
    let mut s = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
    );
    let mut hay = false;
    for seg in &doc.pie_repetido {
        if seg.en_primera {
            s.push_str(&xml_parrafo_repetido(
                seg,
                &seg.alineacion,
                "1",
                doc.total_paginas,
                ctx,
            ));
            hay = true;
        }
    }
    if !hay {
        // Párrafo vacío con el mismo espaciado explícito que el
        // repetido (ver el encabezado de primera página).
        s.push_str("<w:p><w:pPr>");
        s.push_str(&espaciado_repetido(0.0));
        s.push_str("</w:pPr></w:p>");
    }
    s.push_str("</w:ftr>");
    s
}

/// ¿Este sectPr es el primero del documento y lleva titlePg +
/// referencias de primera página? (v0.56) Solo el primer sectPr
/// del documento (con portada, el de la portada; sin ella, el
/// primer cierre de sección o de columnas, o el sectPr final si no
/// hay cierres) y solo cuando algún bloque repetido falta en la
/// página 1. `primera` la lleva el escritor (ver primera_sectpr).
fn es_primera_sectpr(ctx: &Ctx, primera: bool) -> bool {
    primera && ctx.primera_sin_repetido
}

/// Referencia de encabezado de primera página (v0.56): va junto a
/// la de por defecto, ANTES de las de pie (en CT_SectPr todas las
/// headerReference van antes que las footerReference).
fn ref_header_primera(ctx: &Ctx, primera: bool) -> String {
    if es_primera_sectpr(ctx, primera) {
        ctx.rel_header_first
            .as_ref()
            .map(|r| {
                format!(
                    r#"<w:headerReference w:type="first" r:id="{}"/>"#,
                    r
                )
            })
            .unwrap_or_default()
    } else {
        String::new()
    }
}

/// Referencia de pie de primera página (v0.56): va con las de pie,
/// tras la de por defecto y la par.
fn ref_footer_primera(ctx: &Ctx, primera: bool) -> String {
    if es_primera_sectpr(ctx, primera) {
        ctx.rel_footer_first
            .as_ref()
            .map(|r| {
                format!(
                    r#"<w:footerReference w:type="first" r:id="{}"/>"#,
                    r
                )
            })
            .unwrap_or_default()
    } else {
        String::new()
    }
}

/// titlePg del primer sectPr (v0.56): misma condición que las
/// referencias (en CT_SectPr va al final, tras pgNumType/cols).
fn title_pg_primera(ctx: &Ctx, primera: bool) -> &'static str {
    if es_primera_sectpr(ctx, primera) {
        "<w:titlePg/>"
    } else {
        ""
    }
}

/// Ajustes del documento (v0.31): solo se emite cuando el folio
/// alterna por paridad, para activar los pies pares e impares.
fn xml_settings() -> String {
    String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:evenAndOddHeaders/></w:settings>"#,
    )
}

/// sectPr de una sección continua a `num` columnas (v0.36): el
/// que cierra una región de columnas dentro de la página. Lleva
/// las referencias de encabezado/pie de la sección actual, el tipo
/// continuo, el tamaño y los márgenes de la página. `pg_num_type`
/// es el pgNumType ya calculado para esta sección (etiquetas o
/// folios medidos; cadena vacía si no lleva).
fn sect_columnas(
    ctx: &Ctx,
    seccion: usize,
    margenes: (f32, f32, f32, f32),
    num: u32,
    espacio_pt: f32,
    ancho_pt: f32,
    alto_pt: f32,
    pg_num_type: &str,
    // ¿Es el primer sectPr del documento? (v0.56, titlePg).
    primera: bool,
) -> String {
    let mut sect = String::from("<w:sectPr>");
    if let Some(r) = ctx.rel_headers.get(seccion) {
        sect.push_str(&format!(
            r#"<w:headerReference w:type="default" r:id="{}"/>"#,
            r
        ));
    }
    sect.push_str(&ref_header_primera(ctx, primera));
    sect.push_str(&xml_footer_refs(ctx));
    sect.push_str(&ref_footer_primera(ctx, primera));
    sect.push_str("<w:type w:val=\"continuous\"/>");
    sect.push_str(&xml_pg_sz(ancho_pt, alto_pt));
    sect.push_str(&xml_pg_mar(margenes, ctx.hay_fondo && !ctx.hay_encabezado_texto, (ctx.distancia_header_pt, ctx.distancia_footer_pt)));
    // (v0.42) El pgNumType va aquí (antes de cols, su sitio en el
    // esquema): sin él las secciones de columnas — casi todo el
    // cuerpo — nunca renumeraban, ni por /PageLabels ni por folios.
    sect.push_str(pg_num_type);
    if num > 1 {
        sect.push_str(&format!(
            "<w:cols w:num=\"{}\" w:space=\"{}\"/>",
            num,
            (espacio_pt * 20.0).round() as i32
        ));
    } else {
        sect.push_str("<w:cols w:num=\"1\"/>");
    }
    sect.push_str(title_pg_primera(ctx, primera));
    sect.push_str("</w:sectPr>");
    sect
}

/// pPr mínimo de 1 pt (v0.43, punto 10): el párrafo portador de un
/// dibujo, una tabla o un salto, sin espaciado y con letra mínima.
/// Por el constructor PPr: spacing < rPr, siempre en orden, en vez
/// de concatenar el literal a mano en cada emisor.
fn ppr_minimo() -> String {
    PPr::new()
        .con(
            "w:spacing",
            "<w:spacing w:after=\"0\" w:before=\"0\" w:line=\"20\" w:lineRule=\"exact\"/>",
        )
        .con("w:rPr", "<w:rPr><w:sz w:val=\"2\"/></w:rPr>")
        .a_xml()
}

/// Cierra la región que termina en el párrafo anterior con el
/// sectPr `sect` (v0.36): lo inserta al final del pPr de ese
/// párrafo si es un párrafo normal sin sectPr; si el bloque
/// anterior no es un párrafo normal (tabla, otro sectPr,
/// marcador), emite un párrafo mínimo de 1 pt con el sectPr
/// (un salto de página pendiente se adosa a ese párrafo).
fn cerrar_con_sectpr(
    s: &mut String,
    span_anterior: Option<(usize, usize)>,
    sect: &str,
    salto_pendiente: &mut bool,
) {
    if let Some((ini, fin)) = span_anterior {
        let anterior = &s[ini..fin];
        if anterior.starts_with("<w:p>") && !anterior.contains("<w:sectPr>") {
            if let Some(rel) = anterior.find("</w:pPr>") {
                s.insert_str(ini + rel, sect);
                return;
            }
        }
    }
    // (v0.43, punto 10) El pPr mínimo usa el constructor: el orden
    // (pageBreakBefore < spacing < rPr < sectPr) lo garantiza el
    // constructor, no la concatenación a mano.
    let ppr = PPr::new()
        .con_si(
            *salto_pendiente,
            "w:pageBreakBefore",
            "<w:pageBreakBefore/>",
        )
        .con(
            "w:spacing",
            "<w:spacing w:after=\"0\" w:before=\"0\" w:line=\"20\" w:lineRule=\"exact\"/>",
        )
        .con("w:rPr", "<w:rPr><w:sz w:val=\"2\"/></w:rPr>")
        .con("w:sectPr", sect)
        .a_xml();
    s.push_str(&format!("<w:p>{}</w:p>", ppr));
    *salto_pendiente = false;
}

/// ¿El portador va detrás del texto (behindDoc=1)? (v0.43, punto
/// 6c) Some(detras) para Forma e ImagenAnclada; un Dibujo rasterizado
/// siempre va delante (behindDoc=0, ver `xml_dibujo_anclado_cuerpo`);
/// None si el bloque no es un portador anclado. La fusión de rachas
/// de portadores solo mezcla portadores con el mismo `detras`: un
/// portador detrás al final de un párrafo que antes trae portadores
/// delante hace que LibreOffice no dibuje los de delante (la
/// contraportada del Cosmos: el escudo del Ministerio y el árbol
/// CSIC, en el mismo párrafo que el rectángulo blanco de respaldo
/// del código de barras, no salían en el render; con el rectángulo
/// en su propio párrafo, o delante de ellos, sí salen).
fn detras_portador(bloque: &Bloque) -> Option<bool> {
    match bloque {
        Bloque::Forma {
            anclado: true,
            detras,
            ..
        } => Some(*detras),
        Bloque::Dibujo { anclado: true, .. } => Some(false),
        Bloque::ImagenAnclada { detras, .. } => Some(*detras),
        // (v0.63, R36) Una caja de texto anclada siempre va delante
        // (behindDoc=0 en `xml_cuadro_texto_anclado`): es portadora
        // y se fusiona en racha como las formas.
        Bloque::CuadroTexto { anclado: true, .. } => Some(false),
        _ => None,
    }
}

/// XML del dibujo anclado de un bloque portador (Forma o Dibujo
/// anclados), o None si el bloque no es un portador anclado.
/// (v0.39, ítem 4: las rachas de portadores se fusionan en un solo
/// párrafo; cada portador suelto cuesta ~3.3 pt de flujo en
/// LibreOffice aunque nominalmente mida 1 pt).
fn xml_dibujo_portador(
    bloque: &Bloque,
    ctx: &Ctx,
    id_dibujo: &mut u32,
    dy_extra_pt: f32,
) -> Option<String> {
    // (v0.63, R36) En una racha fusionada, el portador k comparte
    // el párrafo del primero: si su ancla es relativa al párrafo,
    // su dy crece en la altura nominal de los portadores que ya
    // no ocupan flujo (1 pt exacto cada uno), para que la caja
    // caiga donde caía con su propio portador.
    let dy = |ancla_parrafo: bool, y_pt: f32| {
        if ancla_parrafo {
            y_pt + dy_extra_pt
        } else {
            y_pt
        }
    };
    match bloque {
        Bloque::Forma {
            forma,
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
            grosor_pt,
            color_trazo,
            color_relleno,
            con_trazo,
            anclado: true,
            detras,
            ancla_parrafo,
            polilineas,
            texto_dentro,
            de_racimo,
            punteado,
            ..
        } => {
            let d = xml_forma_anclada(
                *forma,
                *x_pt,
                dy(*ancla_parrafo, *y_pt),
                *ancho_pt,
                *alto_pt,
                *grosor_pt,
                *color_trazo,
                *color_relleno,
                *con_trazo,
                *detras,
                *ancla_parrafo,
                polilineas,
                *id_dibujo,
                &xml_texto_dentro(texto_dentro, ctx),
                *de_racimo,
                *punteado,
            );
            *id_dibujo += 1;
            Some(d)
        }
        Bloque::Dibujo {
            medio,
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
            anclado: true,
            ancla_parrafo,
            espacio_antes_pt: _,
        } => {
            let rid = ctx.rel_medios.get(medio).cloned().unwrap_or_default();
            let d = xml_dibujo_anclado_cuerpo(
                &rid,
                *x_pt,
                dy(*ancla_parrafo, *y_pt),
                *ancho_pt,
                *alto_pt,
                *id_dibujo,
                *ancla_parrafo,
            );
            *id_dibujo += 1;
            Some(d)
        }
        Bloque::ImagenAnclada {
            medio,
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
            descripcion,
            detras,
            ancla_parrafo,
            ..
        } => {
            // (v0.40) Una foto anclada es también un portador: en
            // racha con la banda u otras fotos se fusiona en un solo
            // párrafo, para que 3 portadores seguidos no cuesten
            // ~10 pt de flujo en LibreOffice.
            let rid = ctx.rel_medios.get(medio).cloned().unwrap_or_default();
            let d = xml_imagen_anclada(
                &rid,
                *x_pt,
                dy(*ancla_parrafo, *y_pt),
                *ancho_pt,
                *alto_pt,
                *id_dibujo,
                descripcion.as_deref(),
                *detras,
                *ancla_parrafo,
            );
            *id_dibujo += 1;
            Some(d)
        }
        Bloque::CuadroTexto {
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
            parrafos,
            borde,
            relleno,
            ancla_parrafo,
            rotacion_grados,
            radio_pt,
            anclado: true,
            ..
        } => {
            // (v0.63, R36) La caja de texto anclada es portadora:
            // las etiquetas de una figura (R23) llegan en racha y
            // cada portador suelto costaba su línea de flujo.
            let d = xml_cuadro_texto_anclado(
                parrafos,
                *x_pt,
                dy(*ancla_parrafo, *y_pt),
                *ancho_pt,
                *alto_pt,
                *borde,
                *relleno,
                *ancla_parrafo,
                *rotacion_grados,
                *radio_pt,
                *id_dibujo,
                ctx,
            );
            *id_dibujo += 1;
            Some(d)
        }
        _ => None,
    }
}

/// (v0.97, R152) Estado del escritor de `document.xml`: la cadena en
/// curso y todo lo que el bucle de bloques recuerda entre bloques
/// (sección y su página de inicio, cierres vistos, salto y marcadores
/// pendientes, columnas de la región en curso, último cierre y si fue
/// de columnas, reinicio visible ya emitido, primera sectPr). Antes
/// eran quince variables sueltas dentro de `xml_documento`.
struct EstadoXmlDocumento {
    s: String,
    id_dibujo: u32,
    reinicio_visible_hecho: bool,
    primera_sectpr: bool,
    seccion: usize,
    pagina_inicio_seccion: u32,
    idx_cierre: usize,
    salto_pendiente: bool,
    marcadores_pendientes: Vec<(u32, String)>,
    indice_bloque: usize,
    span_anterior: Option<(usize, usize)>,
    cols_actual: u32,
    espacio_actual: f32,
    tam_actual: (f32, f32),
    ultimo_cierre: usize,
    cierre_columnas_final: bool,
}

/// (v0.97, R152) Portada a sangre en su propia sección. Extraído
/// verbatim de `xml_documento`; `primero` es el bloque 0 ya consumido
/// del iterador (solo se llama si hay portada).
fn xml_portada_documento(
    estado: &mut EstadoXmlDocumento,
    doc: &DocumentoSalida,
    ctx: &Ctx,
    hay_cambio_seccion: bool,
    primero: Option<&Bloque>,
) {
// La portada va a sangre en su propia sección (márgenes cero, la
// imagen en línea a tamaño completo de la primera página) y sin
// encabezado ni pie: la sección lleva titlePg y un encabezado de
// primera página vacío, así no se duplican los logos ni aparece
// la banda azul del membrete. El sectPr va en este mismo
// párrafo: es el último de la sección y el salto a la siguiente
// es nextPage. El párrafo no lleva espaciado: la línea mide
// exactamente lo que mide la imagen, así no sobra una página en
// blanco entre la portada y el resto.
if let Some(Bloque::Imagen { medio, .. }) = primero {
    let rid = ctx.rel_medios.get(medio).cloned().unwrap_or_default();
    let (ancho_pag, alto_pag) = doc.tamano_primera_pagina;
    let (ancho_pag, alto_pag) = if ancho_pag > 0.0 && alto_pag > 0.0 {
        (ancho_pag, alto_pag)
    } else {
        (612.0, 792.0)
    };
    // (v0.43, punto 10) El sectPr se junta primero en su
    // cadena y el pPr sale por el constructor (spacing <
    // sectPr); antes se concatenaba a mano en s.
    let mut sect = String::from("<w:sectPr>");
    if let Some(r) = &ctx.rel_header_first {
        sect.push_str(&format!(
            r#"<w:headerReference w:type="first" r:id="{}"/>"#,
            r
        ));
    }
    // (v0.56) Pie de primera página: la portada también puede
    // llevar el pie repetido (o no llevarlo, si falta en ella).
    if let Some(r) = &ctx.rel_footer_first {
        sect.push_str(&format!(
            r#"<w:footerReference w:type="first" r:id="{}"/>"#,
            r
        ));
    }
    sect.push_str("<w:type w:val=\"nextPage\"/>");
    sect.push_str(&xml_pg_sz(ancho_pag, alto_pag));
    sect.push_str("<w:pgMar w:top=\"0\" w:right=\"0\" w:bottom=\"0\" w:left=\"0\" w:header=\"0\" w:footer=\"0\" w:gutter=\"0\"/>");
    let mut pg_num_type = xml_pg_num_type(
        &doc.etiquetas_pagina,
        1,
        &doc.folios_medidos,
        doc.desfase_folio,
    );
    // (v0.42) Si no hay ningún CambioSeccion, la portada es
    // la única sección nextPage y lleva el reinicio visible:
    // 1 + desfase del primer folio. Con CambioSeccion, el
    // reinicio va en el primer cierre de sección (abajo).
    if pg_num_type.is_empty() && !hay_cambio_seccion {
        if let Some(inicio) = inicio_primer_reinicio(1, &doc.folios_medidos) {
            pg_num_type = format!(
                "<w:pgNumType w:fmt=\"decimal\" w:start=\"{}\"/>",
                inicio
            );
        }
    }
    if !pg_num_type.is_empty() {
        estado.reinicio_visible_hecho = true;
    }
    sect.push_str(&pg_num_type);
    // (v0.56) titlePg si hay alguna parte de primera página
    // (encabezado o pie): sin él Word ignora las referencias
    // de primera página.
    if ctx.rel_header_first.is_some() || ctx.rel_footer_first.is_some() {
        sect.push_str("<w:titlePg/>");
    }
    sect.push_str("</w:sectPr>");
    // (v0.56) El sectPr de la portada era el primero del
    // documento: los siguientes ya no llevan titlePg.
    estado.primera_sectpr = false;
    let ppr = PPr::new()
        .con(
            "w:spacing",
            "<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/>",
        )
        .con("w:sectPr", sect)
        .a_xml();
    estado.s.push_str(&format!("<w:p>{}<w:r>", ppr));
    estado.s.push_str(&xml_dibujo_en_linea(
        &rid, ancho_pag, alto_pag, estado.id_dibujo, None,
    ));
    estado.id_dibujo += 1;
    estado.s.push_str("</w:r></w:p>");
}
}

/// (v0.97, R152) Racha de dibujos anclados en un solo párrafo
/// portador. Extraído verbatim de `xml_documento`; devuelve true si
/// el bloque se emitió como racha (el bucle sigue sin contar índice,
/// como antes) y false si debe seguir su camino normal.
fn xml_racha_portadores<'a>(
    estado: &mut EstadoXmlDocumento,
    ctx: &Ctx,
    bloque: &'a Bloque,
    bloques: &mut std::iter::Peekable<std::slice::Iter<'a, Bloque>>,
    inicio_bloque: usize,
) -> bool {
// (v0.39, ítem 4) Racha de dibujos anclados: varios bloques
// portadores seguidos (las barras del código de barras, cada
// una en su propio párrafo de 1 pt) se emiten en UN solo
// párrafo con un <w:r> por dibujo. Cada portador cuesta en
// LibreOffice ~3.3 pt aunque nominalmente mida 1 pt, así que
// 27 portadores comían ~88 pt de flujo y el panel se
// derramaba a otra página. Los anclajes son absolutos
// (relativeFrom=page), así que el párrafo que los hospeda no
// afecta a su posición; solo se fusionan rachas consecutivas
// para no reordenar nada. Un portador suelto sigue su camino
// normal (brazos Forma/Dibujo/ImagenAnclada). (v0.40) Las
// fotos ancladas también se fusionan: banda + 2 fotos de
// p.85 son 1 párrafo en vez de 3, como en el caso calibrado.
// Si alguna foto de la racha lleva keepNext, el párrafo
// fusionado lo hereda.
// (v0.43, punto 6c) La racha se corta cuando cambia el
// `detras`: un portador detrás (behindDoc=1) al final de un
// párrafo que antes trae portadores delante (behindDoc=0)
// hace que LibreOffice no dibuje los de delante (ver
// `detras_portador`). Cada lado queda en su propio párrafo
// portador; los anclajes son absolutos de página, así que la
// posición no cambia.
// (v0.63, R36) Las cajas de texto ancladas también son
// portadoras: las etiquetas de una figura vectorial (R23)
// llegan en racha y cada una pagaba su párrafo de 1 pt,
// inflando el flujo (OmniDocBench: 164 cajas). Al fusionar,
// el dy de cada ancla relativa al párrafo crece 1 pt por
// portador previo de la racha (ver `xml_dibujo_portador`).
if matches!(
    bloque,
    Bloque::Forma { anclado: true, .. }
        | Bloque::Dibujo { anclado: true, .. }
        | Bloque::ImagenAnclada { .. }
        | Bloque::CuadroTexto { anclado: true, .. }
) && matches!(
    bloques.peek(),
    Some(
        Bloque::Forma { anclado: true, .. }
            | Bloque::Dibujo { anclado: true, .. }
            | Bloque::ImagenAnclada { .. }
            | Bloque::CuadroTexto { anclado: true, .. }
    )
) {
    let mut dibujos: Vec<String> = Vec::new();
    let detras_racha = detras_portador(bloque).unwrap_or(false);
    let mut keep_next = matches!(
        bloque,
        Bloque::ImagenAnclada {
            keep_next: true,
            ..
        }
    );
    if let Some(d) = xml_dibujo_portador(bloque, ctx, &mut estado.id_dibujo, 0.0) {
        dibujos.push(d);
    }
    let mut en_racha = 1usize;
    while matches!(
        bloques.peek(),
        Some(
            Bloque::Forma { anclado: true, .. }
                | Bloque::Dibujo { anclado: true, .. }
                | Bloque::ImagenAnclada { .. }
                | Bloque::CuadroTexto { anclado: true, .. }
        )
    ) && bloques
        .peek()
        .and_then(|b| detras_portador(b))
        == Some(detras_racha)
    {
        let sig = bloques.next().unwrap();
        keep_next |= matches!(
            sig,
            Bloque::ImagenAnclada {
                keep_next: true,
                ..
            }
        );
        if let Some(d) =
            xml_dibujo_portador(sig, ctx, &mut estado.id_dibujo, en_racha as f32)
        {
            dibujos.push(d);
        }
        en_racha += 1;
    }
    // (v0.42, punto 10) pPr por el constructor PPr: keepNext
    // < pageBreakBefore < spacing < rPr. En v0.41 salía
    // pageBreakBefore antes de keepNext.
    let ppr = PPr::new()
        .con_si(keep_next, "w:keepNext", "<w:keepNext/>")
        .con_si(
            estado.salto_pendiente,
            "w:pageBreakBefore",
            "<w:pageBreakBefore/>",
        )
        .con(
            "w:spacing",
            "<w:spacing w:after=\"0\" w:before=\"0\" w:line=\"20\" w:lineRule=\"exact\"/>",
        )
        .con("w:rPr", "<w:rPr><w:sz w:val=\"2\"/></w:rPr>")
        .a_xml();
    estado.salto_pendiente = false;
    estado.s.push_str(&format!(
        "<w:p>{}{}",
        ppr,
        tomar_marcadores(&mut estado.marcadores_pendientes)
    ));
    for d in dibujos {
        estado.s.push_str("<w:r>");
        estado.s.push_str(&d);
        estado.s.push_str("</w:r>");
    }
    estado.s.push_str("</w:p>");
    estado.span_anterior = Some((inicio_bloque, estado.s.len()));
    return true;
}
    false
}

/// (v0.97, R152) Brazo Bloque::Parrafo de `xml_documento`,
/// extraído verbatim.
fn xml_bloque_parrafo(
    estado: &mut EstadoXmlDocumento,
    doc: &DocumentoSalida,
    ctx: &Ctx,
    bloque: &Bloque,
) {
    let Bloque::Parrafo {
        corridas,
        estilo,
        lista,
        espacio_antes_pt,
        espacio_despues_pt,
        centrado,
        justificado,
        colgante_pt,
        sangria_derecha_pt,
        alineacion_derecha,
        sombreado,
        capitular,
        sangria_izquierda_pt,
        keep_next,
        paso_linea_pt,
        linea_exacta_panel,
        borde_inferior,
        ..
    } = bloque else { unreachable!("brazo distinto de Parrafo") };
    // Comentarios anclados a este párrafo (v0.11).
    let ids_comentarios: Vec<u32> = doc
        .comentarios
        .iter()
        .enumerate()
        .filter(|(_, c)| c.bloque == estado.indice_bloque)
        .map(|(id, _)| id as u32)
        .collect();
    estado.s.push_str(&xml_parrafo(
        corridas,
        *estilo,
        *lista,
        *espacio_antes_pt,
        *espacio_despues_pt,
        *centrado,
        *justificado,
        *colgante_pt,
        *sangria_derecha_pt,
        *alineacion_derecha,
        sombreado.as_deref(),
        *capitular,
        *sangria_izquierda_pt,
        *keep_next,
        *paso_linea_pt,
        *linea_exacta_panel,
        ctx,
        estado.salto_pendiente,
        &ids_comentarios,
        &estado.marcadores_pendientes,
        *borde_inferior,
        false,
    ));
    estado.marcadores_pendientes.clear();
    estado.salto_pendiente = false;
}

/// (v0.97, R152) Brazo Bloque::Tabla de `xml_documento`,
/// extraído verbatim.
fn xml_bloque_tabla(
    estado: &mut EstadoXmlDocumento,
    _doc: &DocumentoSalida,
    ctx: &Ctx,
    bloque: &Bloque,
) {
    let Bloque::Tabla {
        anchos_pt,
        titulo,
        encabezado,
        filas,
        con_bordes,
        bordes_medidos,
        relleno_vertical_pt,
        medidas_fila,
        sangria_pt,
        ..
    } = bloque else { unreachable!("brazo distinto de Tabla") };
    // Una tabla no admite pageBreakBefore: si había un
    // salto pendiente (no debería: el brazo SaltoPagina
    // ya lo resuelve mirando el bloque siguiente), se
    // escribe el párrafo mínimo antes de la tabla.
    if estado.salto_pendiente {
        estado.s.push_str(&format!("<w:p>{}{}<w:r><w:br w:type=\"page\"/></w:r></w:p>", ppr_minimo(), tomar_marcadores(&mut estado.marcadores_pendientes)));
        estado.salto_pendiente = false;
    } else if !estado.marcadores_pendientes.is_empty() {
        // La tabla abre una página destino (sin salto
        // pendiente): los marcadores van en un párrafo
        // mínimo propio antes de la tabla.
        estado.s.push_str(&format!("<w:p>{}{}</w:p>", ppr_minimo(), tomar_marcadores(&mut estado.marcadores_pendientes)));
    }
    estado.s.push_str(&xml_tabla(
        anchos_pt,
        titulo,
        encabezado,
        filas,
        *con_bordes,
        *bordes_medidos,
        *relleno_vertical_pt,
        medidas_fila,
        *sangria_pt,
        ctx,
    ));
}

/// (v0.97, R152) Brazo Bloque::Imagen de `xml_documento`,
/// extraído verbatim.
fn xml_bloque_imagen(
    estado: &mut EstadoXmlDocumento,
    _doc: &DocumentoSalida,
    ctx: &Ctx,
    bloque: &Bloque,
) {
    let Bloque::Imagen {
        medio,
        ancho_pt,
        alto_pt,
        descripcion,
        alineacion,
        espacio_antes_pt,
        sombreado,
        sangria_izquierda_pt,
        sangria_derecha_pt,
        keep_next,
    } = bloque else { unreachable!("brazo distinto de Imagen") };
    let rid = ctx.rel_medios.get(medio).cloned().unwrap_or_default();
    // Limita el ancho al ancho útil del documento (antes
    // fijo 468 pt, el de Carta: encogía las imágenes de
    // las diapositivas a la mitad).
    let (mut a, mut h) = (*ancho_pt, *alto_pt);
    let max_ancho = ctx.ancho_util_max_pt;
    if a > max_ancho {
        h = h * max_ancho / a;
        a = max_ancho;
    }
    // Espacio antes medido (v0.19): el hueco entre el
    // bloque anterior y la imagen; sin él las portadas
    // salían más compactas que el original.
    let antes_xml = if *espacio_antes_pt > 0.0 {
        format!(
            " w:before=\"{}\"",
            (*espacio_antes_pt * 20.0).round() as i32
        )
    } else {
        String::new()
    };
    // Espaciado medido (v0.4): el párrafo de la imagen lleva
    // el después del cuerpo y el paso del cuerpo como
    // múltiplo (auto, no exacto: con exacto la línea se
    // quedaría en el paso y la imagen se cortaría). El
    // múltiplo usa el sencillo estimado de 1.2 × tamaño,
    // igual que en las celdas. La alineación (v0.18) va en
    // el mismo pPr: una imagen centrada en la página sale
    // centrada, no pegada al margen izquierdo.
    let jc = xml_jc_imagen(*alineacion);
    // (v0.31) Figura en columna lateral: sombreado del
    // párrafo (el azul de la columna), sangrías que lo
    // estrechan al ancho de la columna y keepNext para que
    // no se parta de su leyenda.
    let shd_xml = match sombreado {
        Some(hex) => format!(
            "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>",
            hex
        ),
        None => String::new(),
    };
    let ind_xml =
        if sangria_izquierda_pt.is_some() || sangria_derecha_pt.is_some() {
            let izq = sangria_izquierda_pt
                .map(|v| (v * 20.0).round() as i32)
                .unwrap_or(0);
            let der = sangria_derecha_pt
                .map(|v| (v * 20.0).round() as i32)
                .unwrap_or(0);
            format!("<w:ind w:left=\"{}\" w:right=\"{}\"/>", izq, der)
        } else {
            String::new()
        };
    // (v0.42, punto 10) pPr por el constructor PPr:
    // keepNext < pageBreakBefore < shd < spacing < ind <
    // jc. En v0.41 salía pageBreakBefore, jc, shd, ind,
    // keepNext, spacing.
    let ppr_imagen = |spacing: String| {
        PPr::new()
            .con_si(*keep_next, "w:keepNext", "<w:keepNext/>")
            .con_si(
                estado.salto_pendiente,
                "w:pageBreakBefore",
                "<w:pageBreakBefore/>",
            )
            .con("w:shd", shd_xml.clone())
            .con("w:spacing", spacing)
            .con("w:ind", ind_xml.clone())
            .con("w:jc", jc)
            .a_xml()
    };
    let mut ppr = String::new();
    if ctx.paso_cuerpo > 0.0 {
        let linea = ((ctx.paso_cuerpo / 1.2) * 240.0).round() as i32;
        // (v0.55, R2b) La imagen no lleva después plano:
        // el hueco a lo que sigue lo lleva el antes medido
        // del párrafo siguiente (ver
        // `espaciado_alrededor_imagenes`); la mediana del
        // documento se pagaba encima (152 imágenes del
        // Chromium × 5,0 pt).
        let despues = 0;
        ppr = ppr_imagen(format!(
            "<w:spacing{} w:after=\"{}\" w:line=\"{}\" w:lineRule=\"auto\"/>",
            antes_xml, despues, linea
        ));
    } else if estado.salto_pendiente
        || !jc.is_empty()
        || !antes_xml.is_empty()
        || !shd_xml.is_empty()
        || !ind_xml.is_empty()
        || *keep_next
    {
        ppr = ppr_imagen(if antes_xml.is_empty() {
            String::new()
        } else {
            format!("<w:spacing{}/>", antes_xml)
        });
    }
    estado.salto_pendiente = false;
    estado.s.push_str(&format!("<w:p>{}{}<w:r>", ppr, tomar_marcadores(&mut estado.marcadores_pendientes)));
    estado.s.push_str(&xml_dibujo_en_linea(
        &rid,
        a,
        h,
        estado.id_dibujo,
        descripcion.as_deref(),
    ));
    estado.id_dibujo += 1;
    estado.s.push_str("</w:r></w:p>");
}

/// (v0.97, R152) Brazo Bloque::ImagenAnclada de `xml_documento`,
/// extraído verbatim.
fn xml_bloque_imagen_anclada(
    estado: &mut EstadoXmlDocumento,
    _doc: &DocumentoSalida,
    ctx: &Ctx,
    bloque: &Bloque,
) {
    let Bloque::ImagenAnclada {
        medio,
        x_pt,
        y_pt,
        ancho_pt,
        alto_pt,
        descripcion,
        detras,
        ancla_parrafo,
        keep_next,
    } = bloque else { unreachable!("brazo distinto de ImagenAnclada") };
    // Foto anclada en su posición medida (v0.40): el
    // párrafo es solo el portador del anclaje, sin
    // espaciado y con letra mínima, para no empujar el
    // flujo (como Dibujo y Forma anclados). La posición
    // y el tamaño NO se topan al ancho útil: son los del
    // PDF. keepNext la une a su pie. `detras` (v0.42,
    // punto 9): el fondo de una sola página va detrás
    // del texto (behindDoc=1).
    let rid = ctx.rel_medios.get(medio).cloned().unwrap_or_default();
    // (v0.42, punto 10) pPr por el constructor PPr:
    // keepNext < pageBreakBefore < spacing < rPr. En v0.41
    // salía pageBreakBefore antes de keepNext.
    let ppr = PPr::new()
        .con_si(*keep_next, "w:keepNext", "<w:keepNext/>")
        .con_si(
            estado.salto_pendiente,
            "w:pageBreakBefore",
            "<w:pageBreakBefore/>",
        )
        .con(
            "w:spacing",
            "<w:spacing w:after=\"0\" w:before=\"0\" w:line=\"20\" w:lineRule=\"exact\"/>",
        )
        .con("w:rPr", "<w:rPr><w:sz w:val=\"2\"/></w:rPr>")
        .a_xml();
    estado.salto_pendiente = false;
    estado.s.push_str(&format!("<w:p>{}{}<w:r>", ppr, tomar_marcadores(&mut estado.marcadores_pendientes)));
    estado.s.push_str(&xml_imagen_anclada(
        &rid,
        *x_pt,
        *y_pt,
        *ancho_pt,
        *alto_pt,
        estado.id_dibujo,
        descripcion.as_deref(),
        *detras,
        *ancla_parrafo,
    ));
    estado.id_dibujo += 1;
    estado.s.push_str("</w:r></w:p>");
}

/// (v0.97, R152) Brazo Bloque::FilaImagenes de `xml_documento`,
/// extraído verbatim.
fn xml_bloque_fila_imagenes(
    estado: &mut EstadoXmlDocumento,
    _doc: &DocumentoSalida,
    ctx: &Ctx,
    bloque: &Bloque,
) {
    let Bloque::FilaImagenes {
        imagenes,
        alineacion,
        espacio_antes_pt,
    } = bloque else { unreachable!("brazo distinto de FilaImagenes") };
    // Varias imágenes de una misma banda, lado a lado en
    // un solo párrafo (como caracteres en una línea): cada
    // una con su tamaño del PDF, topado al ancho útil.
    let jc = xml_jc_imagen(*alineacion);
    // Espacio antes medido (v0.19): igual que en Imagen.
    let antes_xml = if *espacio_antes_pt > 0.0 {
        format!(
            " w:before=\"{}\"",
            (*espacio_antes_pt * 20.0).round() as i32
        )
    } else {
        String::new()
    };
    let mut ppr = String::new();
    // (v0.42, punto 10) pPr por el constructor PPr:
    // pageBreakBefore < spacing < jc. En v0.41 salía
    // pageBreakBefore, jc, spacing.
    if ctx.paso_cuerpo > 0.0 {
        let linea = ((ctx.paso_cuerpo / 1.2) * 240.0).round() as i32;
        // (v0.55, R2b) La fila de imágenes no lleva
        // después plano: el hueco a lo que sigue lo lleva
        // el antes medido del párrafo siguiente (ver
        // `espaciado_alrededor_imagenes`).
        let despues = 0;
        ppr = PPr::new()
            .con_si(
                estado.salto_pendiente,
                "w:pageBreakBefore",
                "<w:pageBreakBefore/>",
            )
            .con(
                "w:spacing",
                format!(
                    "<w:spacing{} w:after=\"{}\" w:line=\"{}\" w:lineRule=\"auto\"/>",
                    antes_xml, despues, linea
                ),
            )
            .con("w:jc", jc)
            .a_xml();
    } else if estado.salto_pendiente || !jc.is_empty() || !antes_xml.is_empty() {
        ppr = PPr::new()
            .con_si(
                estado.salto_pendiente,
                "w:pageBreakBefore",
                "<w:pageBreakBefore/>",
            )
            .con(
                "w:spacing",
                if antes_xml.is_empty() {
                    String::new()
                } else {
                    format!("<w:spacing{}/>", antes_xml)
                },
            )
            .con("w:jc", jc)
            .a_xml();
    }
    estado.salto_pendiente = false;
    estado.s.push_str(&format!(
        "<w:p>{}{}",
        ppr,
        tomar_marcadores(&mut estado.marcadores_pendientes)
    ));
    for el in imagenes {
        // Hueco medido antes de este elemento (v0.27): se
        // emite como una corrida de espacio con ancho
        // medido. Sin ella, los dibujos en línea salen
        // pegados y en Word se cierra el hueco que el PDF
        // sí tenía (la portada del Cosmos: 20 pt entre el
        // panel gris y la foto). Un espacio en Calibri
        // 10pt (la fuente por defecto del documento) mide
        // ~1,36pt; el resto va en w:spacing (vigésimas de
        // punto), que Word aplica tras cada carácter. Si
        // el elemento se recorta al ancho útil, el hueco
        // se escala con el mismo factor.
        let hueco_ef = {
            let hueco = el.hueco_antes_pt();
            let ancho_orig = el.ancho_pt();
            if ancho_orig > ctx.ancho_util_max_pt && ancho_orig > 0.0 {
                hueco * ctx.ancho_util_max_pt / ancho_orig
            } else {
                hueco
            }
        };
        if hueco_ef >= 2.0 {
            let extra = ((hueco_ef - 1.36) * 20.0).round() as i32;
            let extra = extra.max(0);
            estado.s.push_str(&format!(
                "<w:r><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:cs=\"Calibri\"/><w:spacing w:val=\"{}\"/><w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr><w:t xml:space=\"preserve\"> </w:t></w:r>",
                extra
            ));
        }
        match el {
            ElementoFila::Imagen {
                medio,
                ancho_pt,
                alto_pt,
                descripcion,
                ..
            } => {
                let rid =
                    ctx.rel_medios.get(medio).cloned().unwrap_or_default();
                let (mut a, mut h) = (*ancho_pt, *alto_pt);
                if a > ctx.ancho_util_max_pt {
                    h = h * ctx.ancho_util_max_pt / a;
                    a = ctx.ancho_util_max_pt;
                }
                estado.s.push_str("<w:r>");
                estado.s.push_str(&xml_dibujo_en_linea(
                    &rid,
                    a,
                    h,
                    estado.id_dibujo,
                    descripcion.as_deref(),
                ));
                estado.id_dibujo += 1;
                estado.s.push_str("</w:r>");
            }
            ElementoFila::Forma {
                forma,
                ancho_pt,
                alto_pt,
                grosor_pt,
                color_trazo,
                color_relleno,
                con_trazo,
                polilineas,
                punteado,
                ..
            } => {
                // Forma en línea dentro de la fila (v0.22):
                // mismo tope de ancho que las imágenes.
                // (v0.60, R12) Una forma con texto dentro no
                // se fusiona en la fila: ElementoFila no
                // lleva texto y se perdería (ver
                // fusionar_forma_en_banda).
                let (mut a, mut h) = (*ancho_pt, *alto_pt);
                if a > ctx.ancho_util_max_pt {
                    h = h * ctx.ancho_util_max_pt / a;
                    a = ctx.ancho_util_max_pt;
                }
                estado.s.push_str("<w:r>");
                estado.s.push_str(&xml_forma_en_linea(
                    *forma,
                    a,
                    h,
                    *ancho_pt,
                    *alto_pt,
                    *grosor_pt,
                    *color_trazo,
                    *color_relleno,
                    *con_trazo,
                    polilineas,
                    estado.id_dibujo,
                    "",
                    false,
                    *punteado,
                ));
                estado.id_dibujo += 1;
                estado.s.push_str("</w:r>");
            }
        }
    }
    estado.s.push_str("</w:p>");
}

/// (v0.97, R152) Brazo Bloque::Dibujo de `xml_documento`,
/// extraído verbatim.
fn xml_bloque_dibujo(
    estado: &mut EstadoXmlDocumento,
    doc: &DocumentoSalida,
    ctx: &Ctx,
    bloque: &Bloque,
) {
    let Bloque::Dibujo {
        medio,
        x_pt,
        y_pt,
        ancho_pt,
        alto_pt,
        anclado,
        ancla_parrafo,
        espacio_antes_pt,
    } = bloque else { unreachable!("brazo distinto de Dibujo") };
    let rid = ctx.rel_medios.get(medio).cloned().unwrap_or_default();
    if *anclado {
        // Anclado en su posición absoluta de la página
        // (diapositiva): el párrafo es solo el portador del
        // anclaje, sin espaciado y con letra mínima, para
        // no empujar el flujo (en una diapositiva cada
        // punto cuenta: la imagen de la diapo 10 ya se
        // derrama por poco). La posición NO se topa al
        // ancho útil: es la del PDF.
        // (v0.43, punto 10) Portador por el constructor.
        let ppr = PPr::new()
            .con_si(
                estado.salto_pendiente,
                "w:pageBreakBefore",
                "<w:pageBreakBefore/>",
            )
            .con(
                "w:spacing",
                "<w:spacing w:after=\"0\" w:before=\"0\" w:line=\"20\" w:lineRule=\"exact\"/>",
            )
            .con("w:rPr", "<w:rPr><w:sz w:val=\"2\"/></w:rPr>")
            .a_xml();
        estado.salto_pendiente = false;
        estado.s.push_str(&format!("<w:p>{}{}<w:r>", ppr, tomar_marcadores(&mut estado.marcadores_pendientes)));
        estado.s.push_str(&xml_dibujo_anclado_cuerpo(
            &rid, *x_pt, *y_pt, *ancho_pt, *alto_pt, estado.id_dibujo, *ancla_parrafo,
        ));
        estado.id_dibujo += 1;
        estado.s.push_str("</w:r></w:p>");
    } else {
        // En línea, como una imagen normal (mismo tope de
        // ancho y mismo espaciado que Bloque::Imagen).
        let (mut a, mut h) = (*ancho_pt, *alto_pt);
        let max_ancho = ctx.ancho_util_max_pt;
        if a > max_ancho {
            h = h * max_ancho / a;
            a = max_ancho;
        }
        // (v0.59, R7) Sangría izquierda medida: reproduce
        // la x del PDF dentro del área de texto.
        let sangria =
            sangria_en_linea(*x_pt, a, doc.margenes.3, ctx.ancho_util_max_pt);
        let ppr = ppr_bloque_en_linea(
            ctx,
            estado.salto_pendiente,
            *espacio_antes_pt,
            sangria,
            h,
        );
        estado.salto_pendiente = false;
        estado.s.push_str(&format!("<w:p>{}{}<w:r>", ppr, tomar_marcadores(&mut estado.marcadores_pendientes)));
        estado.s.push_str(&xml_dibujo_en_linea(&rid, a, h, estado.id_dibujo, None));
        estado.id_dibujo += 1;
        estado.s.push_str("</w:r></w:p>");
    }
}

/// (v0.97, R152) Brazo Bloque::Forma de `xml_documento`,
/// extraído verbatim.
fn xml_bloque_forma(
    estado: &mut EstadoXmlDocumento,
    doc: &DocumentoSalida,
    ctx: &Ctx,
    bloque: &Bloque,
) {
    let Bloque::Forma {
        forma,
        x_pt,
        y_pt,
        ancho_pt,
        alto_pt,
        grosor_pt,
        color_trazo,
        color_relleno,
        con_trazo,
        anclado,
        detras,
        ancla_parrafo,
        polilineas,
        espacio_antes_pt,
        texto_dentro,
        de_racimo,
        punteado,
        ..
    } = bloque else { unreachable!("brazo distinto de Forma") };
    // (v0.60, R12) Texto dentro de la forma, ya
    // renderizado (vacío si la forma no contiene texto).
    let contenido = xml_texto_dentro(texto_dentro, ctx);
    if *anclado {
        // Anclada en su posición absoluta de la página
        // (diapositiva, o banda de página detrás del
        // texto): el párrafo es solo el portador del
        // anclaje, sin espaciado (como Dibujo).
        // (v0.43, punto 10) Portador por el constructor.
        let ppr = PPr::new()
            .con_si(
                estado.salto_pendiente,
                "w:pageBreakBefore",
                "<w:pageBreakBefore/>",
            )
            .con(
                "w:spacing",
                "<w:spacing w:after=\"0\" w:before=\"0\" w:line=\"20\" w:lineRule=\"exact\"/>",
            )
            .con("w:rPr", "<w:rPr><w:sz w:val=\"2\"/></w:rPr>")
            .a_xml();
        estado.salto_pendiente = false;
        estado.s.push_str(&format!("<w:p>{}{}<w:r>", ppr, tomar_marcadores(&mut estado.marcadores_pendientes)));
        estado.s.push_str(&xml_forma_anclada(
            *forma,
            *x_pt,
            *y_pt,
            *ancho_pt,
            *alto_pt,
            *grosor_pt,
            *color_trazo,
            *color_relleno,
            *con_trazo,
            *detras,
            *ancla_parrafo,
            polilineas,
            estado.id_dibujo,
            &contenido,
            *de_racimo,
            *punteado,
        ));
        estado.id_dibujo += 1;
        estado.s.push_str("</w:r></w:p>");
    } else {
        // En línea, como una imagen normal (mismo tope de
        // ancho y mismo espaciado que Bloque::Imagen).
        let (mut a, mut h) = (*ancho_pt, *alto_pt);
        let max_ancho = ctx.ancho_util_max_pt;
        if a > max_ancho {
            h = h * max_ancho / a;
            a = max_ancho;
        }
        // (v0.59, R7) Sangría izquierda medida: reproduce
        // la x del PDF dentro del área de texto.
        let sangria =
            sangria_en_linea(*x_pt, a, doc.margenes.3, ctx.ancho_util_max_pt);
        let ppr = ppr_bloque_en_linea(
            ctx,
            estado.salto_pendiente,
            *espacio_antes_pt,
            sangria,
            h,
        );
        estado.salto_pendiente = false;
        estado.s.push_str(&format!("<w:p>{}{}<w:r>", ppr, tomar_marcadores(&mut estado.marcadores_pendientes)));
        estado.s.push_str(&xml_forma_en_linea(
            *forma,
            a,
            h,
            *ancho_pt,
            *alto_pt,
            *grosor_pt,
            *color_trazo,
            *color_relleno,
            *con_trazo,
            polilineas,
            estado.id_dibujo,
            &contenido,
            *de_racimo,
            *punteado,
        ));
        estado.id_dibujo += 1;
        estado.s.push_str("</w:r></w:p>");
    }
}

/// (v0.97, R152) Brazo Bloque::CuadroTexto de `xml_documento`,
/// extraído verbatim.
fn xml_bloque_cuadro_texto(
    estado: &mut EstadoXmlDocumento,
    doc: &DocumentoSalida,
    ctx: &Ctx,
    bloque: &Bloque,
) {
    let Bloque::CuadroTexto {
        x_pt,
        y_pt,
        ancho_pt,
        alto_pt,
        parrafos,
        borde,
        relleno,
        ancla_parrafo,
        rotacion_grados,
        anclado,
        espacio_antes_pt,
        radio_pt,
        ..
    } = bloque else { unreachable!("brazo distinto de CuadroTexto") };
    if *anclado {
        // Cuadro de texto anclado (v0.11): el párrafo es solo
        // el portador del anclaje, sin espaciado (como
        // Dibujo/Forma). Con ancla_parrafo (v0.53) el ancla es
        // relativa al portador (el cuadro viaja con su texto);
        // sin ella, absoluta de página (lo de siempre).
        // (v0.43, punto 10) Portador por el constructor.
        let ppr = PPr::new()
            .con_si(
                estado.salto_pendiente,
                "w:pageBreakBefore",
                "<w:pageBreakBefore/>",
            )
            .con(
                "w:spacing",
                "<w:spacing w:after=\"0\" w:before=\"0\" w:line=\"20\" w:lineRule=\"exact\"/>",
            )
            .con("w:rPr", "<w:rPr><w:sz w:val=\"2\"/></w:rPr>")
            .a_xml();
        estado.salto_pendiente = false;
        estado.s.push_str(&format!("<w:p>{}{}<w:r>", ppr, tomar_marcadores(&mut estado.marcadores_pendientes)));
        estado.s.push_str(&xml_cuadro_texto_anclado(
            parrafos,
            *x_pt,
            *y_pt,
            *ancho_pt,
            *alto_pt,
            *borde,
            *relleno,
            *ancla_parrafo,
            *rotacion_grados,
            *radio_pt,
            estado.id_dibujo,
            ctx,
        ));
        estado.id_dibujo += 1;
        estado.s.push_str("</w:r></w:p>");
    } else {
        // En línea (v0.59, R7): párrafo propio con la
        // sangría izquierda medida y el antes medido,
        // como una forma en línea.
        let (mut a, mut h) = (*ancho_pt, *alto_pt);
        let max_ancho = ctx.ancho_util_max_pt;
        if a > max_ancho {
            h = h * max_ancho / a;
            a = max_ancho;
        }
        let sangria =
            sangria_en_linea(*x_pt, a, doc.margenes.3, ctx.ancho_util_max_pt);
        let ppr = ppr_bloque_en_linea(
            ctx,
            estado.salto_pendiente,
            *espacio_antes_pt,
            sangria,
            h,
        );
        estado.salto_pendiente = false;
        estado.s.push_str(&format!("<w:p>{}{}<w:r>", ppr, tomar_marcadores(&mut estado.marcadores_pendientes)));
        estado.s.push_str(&xml_cuadro_texto_en_linea(
            parrafos,
            a,
            h,
            *borde,
            *relleno,
            *radio_pt,
            estado.id_dibujo,
            ctx,
        ));
        estado.id_dibujo += 1;
        estado.s.push_str("</w:r></w:p>");
    }
}

/// (v0.97, R152) Brazo Bloque::CambioSeccion de `xml_documento`,
/// extraído verbatim.
fn xml_bloque_cambio_seccion(
    estado: &mut EstadoXmlDocumento,
    doc: &DocumentoSalida,
    ctx: &Ctx,
    bloque: &Bloque,
) {
    let Bloque::CambioSeccion {
        ancho_pt,
        alto_pt,
        margenes,
    } = bloque else { unreachable!("brazo distinto de CambioSeccion") };
    // (v0.42, punto 2) La sección que termina aquí tenía
    // este tamaño (formato u orientación distintos a los
    // de la página siguiente, o fondos distintos): su
    // sectPr (salto nextPage) se adosa al último párrafo
    // real de la sección con cerrar_con_sectpr, en vez
    // de emitirse en un párrafo vacío propio. El párrafo
    // vacío tiene altura no nula: cuando la página
    // anterior ya está llena (una portadilla que llena
    // su página), ese párrafo se derrama a una página
    // nueva y el salto nextPage abre otra más, así que
    // Word muestra una página en blanco entre la
    // portada y el texto (el Cosmos: p. 4 en blanco en
    // el teléfono del usuario). Adosado al párrafo
    // anterior, el sectPr no añade altura y nada puede
    // derramarse: la regla es geométrica (depende de lo
    // llena que esté la página, no del capítulo) y vale
    // para todo cambio de sección. Es el mismo patrón
    // que el cierre de columnas (v0.35/v0.36) y el
    // comparador ya cuenta el párrafo real que cierra
    // una sección con su sectPr; si el bloque anterior
    // no es un párrafo normal (tabla, otro sectPr),
    // cerrar_con_sectpr emite un párrafo mínimo de 1 pt.
    // Un salto pendiente aquí se descarta ANTES de
    // adosar: el cambio de sección ya fuerza página
    // nueva, y un pageBreakBefore en el párrafo mínimo
    // (o pendiente para el párrafo siguiente) sumaría
    // otra página en blanco.
    estado.salto_pendiente = false;
    let mut sect = String::from("<w:sectPr>");
    if let Some(r) = ctx.rel_headers.get(estado.seccion) {
        sect.push_str(&format!(
            r#"<w:headerReference w:type="default" r:id="{}"/>"#,
            r
        ));
    }
    sect.push_str(&ref_header_primera(ctx, estado.primera_sectpr));
    sect.push_str(&xml_footer_refs(ctx));
    sect.push_str(&ref_footer_primera(ctx, estado.primera_sectpr));
    sect.push_str("<w:type w:val=\"nextPage\"/>");
    sect.push_str(&xml_pg_sz(*ancho_pt, *alto_pt));
    // (v0.33) Una sección de paneles impuestos lleva sus
    // márgenes mínimos; si no, los globales del documento
    // con el tope por el membrete de esta sección
    // (v0.45, WC).
    sect.push_str(&xml_pg_mar(
        margenes.unwrap_or_else(|| margenes_seccion(doc, estado.seccion)),
        ctx.hay_fondo && !ctx.hay_encabezado_texto,
        (ctx.distancia_header_pt, ctx.distancia_footer_pt),
    ));
    // (v0.42) El pgNumType de esta sección es, en general,
    // el del folio medido o el desfase modal. Pero el
    // PRIMER reinicio visible se ancla en el desfase del
    // PRIMER folio: LibreOffice ignora el pgNumType de las
    // secciones continuas, así que solo los reinicios
    // nextPage se ven, y el primero debe cubrir las
    // páginas iniciales, donde el desfase aún no ha
    // llegado a su valor modal (el PDF omite páginas de
    // portada entre los primeros folios). Sin folios
    // medidos, sin reinicio previo o si la sección ya
    // empieza tras el primer folio, vale el general.
    let mut pg_num_type = xml_pg_num_type(
        &doc.etiquetas_pagina,
        estado.pagina_inicio_seccion,
        &doc.folios_medidos,
        doc.desfase_folio,
    );
    if pg_num_type.is_empty() && !estado.reinicio_visible_hecho {
        if let Some(inicio) =
            inicio_primer_reinicio(estado.pagina_inicio_seccion, &doc.folios_medidos)
        {
            pg_num_type = format!(
                "<w:pgNumType w:fmt=\"decimal\" w:start=\"{}\"/>",
                inicio
            );
        }
    }
    if !pg_num_type.is_empty() {
        estado.reinicio_visible_hecho = true;
    }
    sect.push_str(&pg_num_type);
    sect.push_str(title_pg_primera(ctx, estado.primera_sectpr));
    sect.push_str("</w:sectPr>");
    // (v0.56) Este era el primer sectPr del documento (o
    // no): los siguientes ya no llevan titlePg.
    estado.primera_sectpr = false;
    cerrar_con_sectpr(&mut estado.s, estado.span_anterior, &sect, &mut estado.salto_pendiente);
    estado.seccion += 1;
    // (v0.42) La sección que empieza aquí arranca en la
    // página registrada en secciones_pagina; el cierre
    // también se consume en cierres_pagina para no
    // desincronizar el índice.
    estado.pagina_inicio_seccion = doc
        .secciones_pagina
        .get(estado.seccion)
        .copied()
        .unwrap_or(estado.pagina_inicio_seccion);
    estado.idx_cierre += 1;
    // (v0.36) La sección que empieza aquí está vacía:
    // un CambioColumnas inmediato no debe cerrarla.
    estado.ultimo_cierre = estado.s.len();
    estado.cierre_columnas_final = false;
}

/// (v0.97, R152) Brazo Bloque::CambioColumnas de `xml_documento`,
/// extraído verbatim.
fn xml_bloque_cambio_columnas(
    estado: &mut EstadoXmlDocumento,
    doc: &DocumentoSalida,
    ctx: &Ctx,
    bloque: &Bloque,
) {
    let Bloque::CambioColumnas {
        num,
        espacio_pt,
        ancho_pt,
        alto_pt,
        minimo,
    } = bloque else { unreachable!("brazo distinto de CambioColumnas") };
    // (v0.36) Este bloque cierra la región anterior con
    // las columnas que ESA región tenía (las recordadas
    // en cols_actual/...) y las del bloque valen para la
    // región siguiente. Con minimo=true (cierre de página
    // de capítulo) el bloque cierra la página con sus
    // propias columnas. Si la región está vacía (nada
    // escrito desde el último cierre) no se cierra nada:
    // solo se actualizan las columnas recordadas.
    let (cierre_num, cierre_espacio, cierre_ancho, cierre_alto) =
        if *minimo {
            (*num, *espacio_pt, *ancho_pt, *alto_pt)
        } else {
            (estado.cols_actual, estado.espacio_actual, estado.tam_actual.0, estado.tam_actual.1)
        };
    if estado.s.len() > estado.ultimo_cierre {
        // (v0.42) El pgNumType de esta sección (etiquetas
        // o folios medidos) se calcula con la página
        // donde empezó la sección actual: sect_columnas
        // solo lo incrusta.
        let pg_num_type = xml_pg_num_type(
            &doc.etiquetas_pagina,
            estado.pagina_inicio_seccion,
            &doc.folios_medidos,
            doc.desfase_folio,
        );
        let sect = sect_columnas(
            ctx,
            estado.seccion,
            margenes_seccion(doc, estado.seccion),
            cierre_num,
            cierre_espacio,
            cierre_ancho,
            cierre_alto,
            &pg_num_type,
            estado.primera_sectpr,
        );
        // (v0.56) Este era el primer sectPr del documento
        // (o no): los siguientes ya no llevan titlePg.
        estado.primera_sectpr = false;
        cerrar_con_sectpr(&mut estado.s, estado.span_anterior, &sect, &mut estado.salto_pendiente);
        // La sección siguiente empieza en la página de
        // este cierre (o en la siguiente si la región
        // cerró al pie de página). Solo cuando se emitió
        // el sectPr: una región vacía no cierra sección
        // y la actual conserva su página de inicio.
        if let Some(p) = doc.cierres_pagina.get(estado.idx_cierre).copied() {
            estado.pagina_inicio_seccion = p;
        }
    }
    // El índice de cierres avanza por cada bloque de
    // cierre visto, se emita o no el sectPr.
    estado.idx_cierre += 1;
    estado.cols_actual = *num;
    estado.espacio_actual = *espacio_pt;
    estado.tam_actual = (*ancho_pt, *alto_pt);
    estado.ultimo_cierre = estado.s.len();
    estado.cierre_columnas_final = true;
}

/// (v0.97, R152) Cierre del documento: marcadores pendientes y
/// sectPr de la última sección. Extraído verbatim de `xml_documento`.
fn xml_cierre_documento(
    estado: &mut EstadoXmlDocumento,
    doc: &DocumentoSalida,
    ctx: &Ctx,
) {
    // Marcadores que quedaron pendientes (la página destino no tenía
    // bloques de contenido): párrafo mínimo propio al final, para que
    // el marcador exista y los enlaces no queden rotos.
    if !estado.marcadores_pendientes.is_empty() {
        estado.s.push_str(&format!("<w:p>{}{}</w:p>", ppr_minimo(), tomar_marcadores(&mut estado.marcadores_pendientes)));
    }
// Última sección: el tamaño de la última página del PDF (formato y
// orientación del original), márgenes de 1 pulgada.
let (ancho_fin, alto_fin) = doc.tamano_ultima_seccion;
let (ancho_fin, alto_fin) = if ancho_fin > 0.0 && alto_fin > 0.0 {
    (ancho_fin, alto_fin)
} else {
    (612.0, 792.0)
};
// (v0.78, R94) Se captura antes de escribir el sectPr final:
// después s ya creció y la comparación no valdría.
let final_continua = estado.cierre_columnas_final && estado.s.len() == estado.ultimo_cierre;
estado.s.push_str("<w:sectPr>");
if let Some(r) = ctx.rel_headers.get(estado.seccion) {
    estado.s.push_str(&format!(
        r#"<w:headerReference w:type="default" r:id="{}"/>"#,
        r
    ));
}
estado.s.push_str(&ref_header_primera(ctx, estado.primera_sectpr));
estado.s.push_str(&xml_footer_refs(ctx));
estado.s.push_str(&ref_footer_primera(ctx, estado.primera_sectpr));
// (v0.78, R94) Ver cierre_columnas_final: sin contenido tras el
// cierre de columnas, la sección final es continua para que las
// columnas se equilibren en la última página.
if final_continua {
    estado.s.push_str("<w:type w:val=\"continuous\"/>");
}
estado.s.push_str(&xml_pg_sz(ancho_fin, alto_fin));
// (v0.33) Si la última sección es de paneles impuestos, sus
// márgenes mínimos; si no, los globales del documento con el
// tope por el membrete de esta sección (v0.45, WC).
estado.s.push_str(&xml_pg_mar(
    doc.margenes_ultima_seccion
        .unwrap_or_else(|| margenes_seccion(doc, estado.seccion)),
    ctx.hay_fondo && !ctx.hay_encabezado_texto,
    (ctx.distancia_header_pt, ctx.distancia_footer_pt),
));
estado.s.push_str(&xml_pg_num_type(
    &doc.etiquetas_pagina,
    estado.pagina_inicio_seccion,
    &doc.folios_medidos,
    doc.desfase_folio,
));
// (v0.36) La última región se gobierna desde este sectPr: si
// quedó a 2 columnas, van aquí (antes no llevaba cols y la
// última región salía siempre a 1 columna). En CT_SectPr, cols
// va DESPUÉS de pgNumType (v0.43, punto 10); en v0.42 iba antes
// de pgMar y de pgNumType.
if estado.cols_actual > 1 {
    estado.s.push_str(&format!(
        "<w:cols w:num=\"{}\" w:space=\"{}\"/>",
        estado.cols_actual,
        (estado.espacio_actual * 20.0).round() as i32
    ));
}
estado.s.push_str(title_pg_primera(ctx, estado.primera_sectpr));
estado.s.push_str("</w:sectPr>");
estado.s.push_str("</w:body></w:document>");
}

fn xml_documento(doc: &DocumentoSalida, ctx: &Ctx) -> String {
    let mut estado = EstadoXmlDocumento {
        s: String::new(),
        id_dibujo: 1,
        reinicio_visible_hecho: false,
        primera_sectpr: true,
        seccion: 0,
        pagina_inicio_seccion: if ctx.hay_portada { 2 } else { 1 },
        idx_cierre: 0,
        salto_pendiente: false,
        marcadores_pendientes: Vec::new(),
        indice_bloque: if ctx.hay_portada { 1 } else { 0 },
        span_anterior: None,
        cols_actual: 1,
        espacio_actual: 18.0,
        tam_actual: doc.tamano_primera_pagina,
        ultimo_cierre: 0,
        cierre_columnas_final: false,
    };
    estado.s.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
    estado.s.push_str("<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\" xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" mc:Ignorable=\"wps\"><w:body>");
    // (v0.42) Si hay algún CambioSeccion, el reinicio visible de
    // numeración va en el primer cierre de sección; si no, en la
    // portada (ver inicio_primer_reinicio).
    let hay_cambio_seccion = doc
        .bloques
        .iter()
        .any(|b| matches!(b, Bloque::CambioSeccion { .. }));
    // Ya se emitió un reinicio visible (nextPage o portada): solo el
    // primero se ancla en el desfase del primer folio.
    let mut bloques = doc.bloques.iter().peekable();
    // (v0.56) ¿El próximo sectPr que se emita es el primero del
    // documento? Solo ese lleva titlePg + referencias de primera
    // página. Con portada, el primero es el de la portada (se pone
    // a false al emitirlo, abajo).
    // (v0.97, R152) Portada (consume el bloque 0 si la hay).
    let primero = if ctx.hay_portada { bloques.next() } else { None };
    xml_portada_documento(&mut estado, doc, ctx, hay_cambio_seccion, primero);
    // Índice de la sección del cuerpo que se está escribiendo: cada
    // CambioSeccion cierra una sección (su sectPr referencia el
    // encabezado de ESA sección) y abre la siguiente.
    // (v0.42) Página del PDF donde empezó la sección actual (la que
    // termina en el próximo cierre): el pgNumType de cada cierre
    // renumera desde el folio de esa página. La primera sección
    // empieza en la 1, o en la 2 si hay portada (como
    // secciones_pagina[0]). Tras un cierre de columnas, la sección
    // siguiente empieza en la página de ese cierre (doc.
    // cierres_pagina); tras un CambioSeccion, en secciones_pagina.
    // Índice en doc.cierres_pagina del próximo bloque de cierre
    // (CambioColumnas o CambioSeccion), en orden de bloques. Se
    // avanza en cada brazo de cierre, se emita o no el sectPr (una
    // región vacía no se cierra, pero el bloque sí se vio).
    // Salto de página pendiente: un SaltoPagina se escribe como
    // pageBreakBefore en el párrafo siguiente (ver el brazo
    // SaltoPagina); aquí se consume.
    // Marcadores internos pendientes (v0.15, Paquete C): un
    // Bloque::Marcador los apila y el bloque de contenido siguiente
    // los consume en su párrafo.
    // Índice del bloque que se está escribiendo (para anclar
    // comentarios y marcadores, v0.11): la portada ya consumió el
    // bloque 0 si hay_portada.
    // (v0.35) Tramo de XML que escribió el bloque anterior, para el
    // cierre de página de capítulo sin párrafo propio (ver el brazo
    // CambioColumnas con minimo=true): el sectPr se inserta en el
    // pPr del párrafo anterior en vez de emitir un párrafo vacío
    // con el sectPr, que LibreOffice derrama a una página en blanco
    // cuando va tras una región a 2 columnas.
    // (v0.36) Columnas de la región que se está escribiendo y
    // posición donde terminó el último cierre de sección: un sectPr
    // en un párrafo gobierna la sección que TERMINA en ese párrafo,
    // así que un CambioColumnas cierra la región anterior con las
    // columnas que ESA región tenía (las recordadas aquí) y las del
    // bloque valen para la región siguiente. El patrón de v0.31
    // emitía el sectPr antes de la región y salía invertido
    // (regiones a 1 columna, huecos a 2). `ultimo_cierre` marca el
    // final del último cierre: si nada se escribió desde entonces,
    // la región está vacía y no se cierra (evita párrafos sueltos).
    if !(estado.tam_actual.0 > 0.0 && estado.tam_actual.1 > 0.0) {
        estado.tam_actual = (612.0, 792.0);
    }
    estado.ultimo_cierre = estado.s.len();
    // (v0.78, R94) ¿El último cierre fue de columnas? Si el
    // documento termina justo tras cerrar una región multicolumna,
    // la sección final vacía debe ser continua: con el nextPage por
    // defecto los renderizadores no equilibran las columnas (el
    // texto llena la primera columna a toda la página y derrama a
    // una página extra casi en blanco).
    while let Some(bloque) = bloques.next() {
        let inicio_bloque = estado.s.len();
        // (v0.97, R152) Racha de portadores anclados.
        if xml_racha_portadores(&mut estado, ctx, bloque, &mut bloques, inicio_bloque) {
            continue;
        }
        match bloque {
            Bloque::Parrafo { .. } => {
                xml_bloque_parrafo(&mut estado, doc, ctx, bloque);
            }
            Bloque::Tabla { .. } => {
                xml_bloque_tabla(&mut estado, doc, ctx, bloque);
            }
            Bloque::Imagen { .. } => {
                xml_bloque_imagen(&mut estado, doc, ctx, bloque);
            }
            Bloque::ImagenAnclada { .. } => {
                xml_bloque_imagen_anclada(&mut estado, doc, ctx, bloque);
            }
            Bloque::FilaImagenes { .. } => {
                xml_bloque_fila_imagenes(&mut estado, doc, ctx, bloque);
            }
            Bloque::Dibujo { .. } => {
                xml_bloque_dibujo(&mut estado, doc, ctx, bloque);
            }
            Bloque::Forma { .. } => {
                xml_bloque_forma(&mut estado, doc, ctx, bloque);
            }
            Bloque::CuadroTexto { .. } => {
                xml_bloque_cuadro_texto(&mut estado, doc, ctx, bloque);
            }
            Bloque::Marcador { nombre } => {
                // Marcador interno (v0.15, Paquete C): no emite nada
                // por sí mismo; se apila y el bloque de contenido
                // siguiente lo adosa a su párrafo.
                let id = ctx.id_marcador.get();
                ctx.id_marcador.set(id + 1);
                estado.marcadores_pendientes.push((id, nombre.clone()));
            }
            Bloque::SaltoPagina => {
                // Salto de página explícito (fin de página del PDF):
                // se escribe como pageBreakBefore en el párrafo
                // siguiente, no como párrafo vacío con el salto. El
                // párrafo vacío, cuando la página anterior quedó
                // justo llena, se quedaba solo en una página nueva y
                // dejaba una página en blanco (LibreOffice y Word).
                // Solo si lo siguiente es una tabla (que no admite
                // pageBreakBefore) se usa el párrafo mínimo (1 pt,
                // sin espaciado). (v0.35) Un CambioColumnas también
                // admite pageBreakBefore (su brazo lo adosa al
                // párrafo del sectPr) y un CambioSeccion ya fuerza
                // página nueva por sí mismo (su brazo descarta el
                // salto pendiente): si no están en la lista, el
                // salto se escribe como párrafo con <w:br> y, tras
                // un cierre de sección de capítulo, LibreOffice
                // suma ese salto al de la sección y deja una página
                // en blanco (cap. 14).
                let siguiente_es_parrafo = matches!(
                    bloques.peek(),
                    Some(
                        Bloque::Parrafo { .. }
                            | Bloque::Imagen { .. }
                            | Bloque::FilaImagenes { .. }
                            | Bloque::ImagenAnclada { .. }
                            | Bloque::Dibujo { .. }
                            | Bloque::Forma { .. }
                            | Bloque::Espaciador { .. }
                            | Bloque::Marcador { .. }
                            | Bloque::CambioColumnas { .. }
                            | Bloque::CambioSeccion { .. }
                    )
                );
                if siguiente_es_parrafo {
                    estado.salto_pendiente = true;
                } else {
                    estado.s.push_str(&format!("<w:p>{}{}<w:r><w:br w:type=\"page\"/></w:r></w:p>", ppr_minimo(), tomar_marcadores(&mut estado.marcadores_pendientes)));
                }
            }
            Bloque::Espaciador { alto_pt } => {
                // Espaciador vertical medido (v0.35): un párrafo
                // vacío de altura exacta (interlineado exacto) que
                // coloca el bloque siguiente en su posición medida del
                // PDF. Un salto pendiente se adosa aquí (es un
                // párrafo real).
                let linea = (*alto_pt * 20.0).round() as i32;
                // (v0.43, punto 10) pPr por el constructor.
                let ppr = PPr::new()
                    .con_si(
                        estado.salto_pendiente,
                        "w:pageBreakBefore",
                        "<w:pageBreakBefore/>",
                    )
                    .con(
                        "w:spacing",
                        format!(
                            "<w:spacing w:after=\"0\" w:before=\"0\" w:line=\"{linea}\" w:lineRule=\"exact\"/>"
                        ),
                    )
                    .con("w:rPr", "<w:rPr><w:sz w:val=\"2\"/></w:rPr>")
                    .a_xml();
                estado.salto_pendiente = false;
                estado.s.push_str(&format!("<w:p>{ppr}{}<w:r><w:t xml:space=\"preserve\"> </w:t></w:r></w:p>", tomar_marcadores(&mut estado.marcadores_pendientes)));
            }
            Bloque::CambioSeccion { .. } => {
                xml_bloque_cambio_seccion(&mut estado, doc, ctx, bloque);
            }
            Bloque::CambioColumnas { .. } => {
                xml_bloque_cambio_columnas(&mut estado, doc, ctx, bloque);
            }
        }
        estado.span_anterior = Some((inicio_bloque, estado.s.len()));
        estado.indice_bloque += 1;
    }
    // (v0.97, R152) Marcadores pendientes y sectPr final.
    xml_cierre_documento(&mut estado, doc, ctx);
    estado.s
}

/// Inicio de numeración de una sección por folios medidos (v0.42):
/// el folio impreso de la página del PDF donde empieza la sección,
/// cuando se midió y no se desvía más de 3 del desfase modal (las
/// primeras páginas con folio pueden desviarse porque el PDF omite
/// folios de la portada: el Cosmos trae 13, 15, 17, 18... con desfase
/// modal +5); si esa página no trae folio medido, la página + el
/// desfase modal. None si la sección empieza antes de la primera
/// página con folio (portada y portadilla no se numeran) o si el
/// inicio saldría menor que 1.
fn inicio_pagina_folio(folios: &[(u32, u32)], desfase: i32, pagina: u32) -> Option<u32> {
    let primera = folios.first()?.0;
    if pagina < primera {
        return None;
    }
    let medido = folios.iter().find(|(p, _)| *p == pagina).map(|(_, f)| *f);
    let inicio = match medido {
        Some(f) if (f as i32 - (pagina as i32 + desfase)).abs() <= 3 => f as i32,
        _ => pagina as i32 + desfase,
    };
    if inicio < 1 {
        None
    } else {
        Some(inicio as u32)
    }
}

/// Inicio del PRIMER reinicio de numeración visible (v0.42): la
/// página donde empieza la primera sección nextPage (portada o
/// primer CambioSeccion) más el desfase del PRIMER folio medido
/// (folio − página de la primera página con folio). LibreOffice
/// ignora el pgNumType de las secciones continuas, así que solo los
/// reinicios nextPage se ven; el primero debe cubrir las páginas
/// iniciales, donde el desfase aún no ha llegado a su valor modal
/// (el PDF omite folios de la portada entre los primeros folios:
/// el Cosmos trae +2 en la primera página con folio y +4 de moda).
/// None si la sección ya empieza tras el primer folio (ahí vale el
/// folio medido o el desfase modal) o si el inicio saldría menor
/// que 1 o el desfase del primer folio es 0 (folio == página).
fn inicio_primer_reinicio(
    pagina_inicio_seccion: u32,
    folios: &[(u32, u32)],
) -> Option<u32> {
    let (primera_pag, primer_folio) = folios.first()?;
    if pagina_inicio_seccion >= *primera_pag {
        return None;
    }
    let desfase = *primer_folio as i32 - *primera_pag as i32;
    let inicio = pagina_inicio_seccion as i32 + desfase;
    if desfase == 0 || inicio < 1 {
        None
    } else {
        Some(inicio as u32)
    }
}

/// pgNumType de la sección que empieza en la página `pagina` del
/// PDF (v0.18): formato (w:fmt) e inicio (w:start) según el rango de
/// /PageLabels que contiene a esa página. El nº es St + el
/// desplazamiento dentro del rango. Sin /PageLabels, el folio
/// impreso medido (v0.42): el campo PAGE muestra el folio del libro,
/// no el nº de página del PDF. Sin /PageLabels ni folios medidos,
/// cadena vacía (Word numera 1, 2, 3... como siempre).
fn xml_pg_num_type(
    etiquetas: &[crate::pdf_entrada::RangoEtiqueta],
    pagina: u32,
    folios: &[(u32, u32)],
    desfase_folio: i32,
) -> String {
    if let Some(rango) = etiquetas.iter().rev().find(|r| r.pagina <= pagina) {
        let fmt = match rango.estilo.as_str() {
            "R" => "upperRoman",
            "r" => "lowerRoman",
            "A" => "upperLetter",
            "a" => "lowerLetter",
            _ => "decimal",
        };
        let inicio = rango.inicio + (pagina - rango.pagina);
        return format!(
            "<w:pgNumType w:fmt=\"{}\" w:start=\"{}\"/>",
            fmt, inicio
        );
    }
    // (v0.42) Sin /PageLabels: el folio impreso medido. Solo cuando
    // hay un desfase real: si folio == página, la numeración de Word
    // ya coincide y no se toca nada.
    if desfase_folio == 0 {
        return String::new();
    }
    let Some(inicio) = inicio_pagina_folio(folios, desfase_folio, pagina) else {
        return String::new();
    };
    format!(
        "<w:pgNumType w:fmt=\"decimal\" w:start=\"{}\"/>",
        inicio
    )
}

/// jc de un párrafo de imagen o fila de imágenes (v0.18): centro o
/// derecha según la alineación medida, vacío si va a la izquierda.
fn xml_jc_imagen(alineacion: crate::modelo::Alineacion) -> &'static str {
    match alineacion {
        crate::modelo::Alineacion::Centro => "<w:jc w:val=\"center\"/>",
        crate::modelo::Alineacion::Derecha => "<w:jc w:val=\"right\"/>",
        _ => "",
    }
}

/// Escribe el documento reconstruido como bytes de un .docx.
/// Valida que una parte XML generada esté bien formada (v0.15,
/// Paquete C): la recorre con quick-xml (etiquetas balanceadas) y
/// rechaza los bytes de control ilegales en XML (0x00-0x08, 0x0B,
/// 0x0C, 0x0E-0x1F; solo \t, \n y \r están permitidos). Si una parte
/// sale inválida, la conversión falla con un error claro en vez de
/// escribir un .docx que Word no puede abrir (el bug P0 de la v0.11:
/// códigos de glifo crudos del PDF que llegaban a document.xml).
/// (v0.42, punto 10) Además valida el orden de los hijos de cada
/// `w:pPr` según el esquema OOXML (`CT_PPr`): ninguna parte sale con
/// un `pPr` fuera de orden, sea cual sea el emisor que lo produjo.
fn validar_xml(nombre: &str, contenido: &[u8]) -> Result<(), Box<dyn Error>> {
    for (i, &b) in contenido.iter().enumerate() {
        if matches!(b, 0x00..=0x08 | 0x0B | 0x0C | 0x0E..=0x1F) {
            return Err(format!(
                "XML inválido en {}: byte de control 0x{:02X} en la posición {}",
                nombre, b, i
            )
            .into());
        }
    }
    let mut lector = quick_xml::Reader::from_reader(contenido);
    lector.config_mut().check_end_names = true;
    let mut buf = Vec::new();
    loop {
        match lector.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Eof) => break,
            Ok(_) => {}
            Err(e) => {
                return Err(format!("XML inválido en {}: {}", nombre, e).into());
            }
        }
        buf.clear();
    }
    // (v0.42, punto 10; ampliado en v0.43) Orden de los hijos según
    // el esquema OOXML, en una sola pasada: w:pPr (CT_PPr), w:rPr
    // (CT_RPr), w:tblPr (CT_TblPr), w:trPr (CT_TrPr), w:tcPr (CT_TcPr)
    // y w:sectPr (CT_SectPr). La puerta por versión: un hijo fuera de
    // orden en cualquiera de ellos hace fallar la conversión con un
    // error claro en vez de escribir un archivo inválido.
    let violaciones = validar_orden_documento(&String::from_utf8_lossy(contenido));
    if !violaciones.is_empty() {
        return Err(format!(
            "Orden de hijos inválido en {} ({} violación(es)):\n{}",
            nombre,
            violaciones.len(),
            violaciones.join("\n")
        )
        .into());
    }
    Ok(())
}

/// Valor de un atributo `nombre="valor"` dentro de un fragmento de
/// XML (búsqueda literal, sin parser: los XML del escritor son
/// cadenas que él mismo genera).
fn extraer_atributo(elemento: &str, nombre: &str) -> Option<String> {
    let patron = format!("{}=\"", nombre);
    let i = elemento.find(&patron)?;
    let resto = &elemento[i + patron.len()..];
    let fin = resto.find('"')?;
    Some(resto[..fin].to_string())
}

/// Nombres de medio (`imageN.ext`) referenciados desde una parte
/// XML: resuelve cada `r:embed="rIdX"` con las relaciones de ESA
/// parte. Cada parte numera sus rId desde 1 (el rId1 de un
/// encabezado no es el rId1 del documento), así que las relaciones
/// de otra parte no valen: por eso la auditoría del análisis
/// completo, que solo miró document.xml, contó como huérfano un
/// grabado que sí estaba referenciado desde un encabezado.
fn medios_referenciados(xml: &str, rels: &str) -> HashSet<String> {
    let mut mapa: HashMap<String, String> = HashMap::new();
    for parte in rels.split("<Relationship") {
        let (Some(id), Some(tgt)) = (
            extraer_atributo(parte, "Id"),
            extraer_atributo(parte, "Target"),
        ) else {
            continue;
        };
        mapa.insert(id, tgt);
    }
    let mut usados: HashSet<String> = HashSet::new();
    let mut resto = xml;
    while let Some(i) = resto.find("r:embed=\"") {
        resto = &resto[i + 9..];
        let Some(fin) = resto.find('"') else {
            break;
        };
        if let Some(tgt) = mapa.get(&resto[..fin]) {
            if let Some(nombre) = tgt.strip_prefix("media/") {
                usados.insert(nombre.to_string());
            }
        }
        resto = &resto[fin + 1..];
    }
    usados
}

/// Auditoría de medios huérfanos (v0.42, punto 9): toda parte de
/// media del paquete debe estar referenciada desde document.xml, un
/// encabezado o un pie. Si alguna imagen queda en el paquete sin que
/// ningún dibujo la use, se pierde en silencio: el grabado de la
/// portada del Cosmos estaba en el paquete con su relación, pero su
/// dibujo nunca se emitió y la portada salió sin él. Devuelve los
/// nombres (`imageN.ext`) huérfanos, ordenados. Los PNG 1×1 de color
/// sólido son medios como los demás: si no se referencian, también
/// se avisan (en la práctica van al encabezado como fondo de color).
/// `archivos` es la lista de partes ya construidas por
/// `escribir_docx`, con sus bytes.
fn auditar_medios(archivos: &[(String, Vec<u8>)]) -> Vec<String> {
    let texto = |nombre: &str| -> String {
        archivos
            .iter()
            .find(|(n, _)| n == nombre)
            .map(|(_, c)| String::from_utf8_lossy(c).into_owned())
            .unwrap_or_default()
    };
    let mut usados: HashSet<String> = HashSet::new();
    let mut auditar_parte = |xml_nombre: String, rels_nombre: String| {
        let xml = texto(&xml_nombre);
        if xml.is_empty() {
            return;
        }
        usados.extend(medios_referenciados(&xml, &texto(&rels_nombre)));
    };
    auditar_parte(
        "word/document.xml".to_string(),
        "word/_rels/document.xml.rels".to_string(),
    );
    let mut n = 1;
    while !texto(&format!("word/header{}.xml", n)).is_empty() {
        auditar_parte(
            format!("word/header{}.xml", n),
            format!("word/_rels/header{}.xml.rels", n),
        );
        n += 1;
    }
    auditar_parte(
        "word/headerFirst.xml".to_string(),
        "word/_rels/headerFirst.xml.rels".to_string(),
    );
    let mut n = 1;
    while !texto(&format!("word/footer{}.xml", n)).is_empty() {
        auditar_parte(
            format!("word/footer{}.xml", n),
            format!("word/_rels/footer{}.xml.rels", n),
        );
        n += 1;
    }
    let mut huerfanas: Vec<String> = archivos
        .iter()
        .filter_map(|(n, _)| n.strip_prefix("word/media/").map(|m| m.to_string()))
        .filter(|m| !usados.contains(m))
        .collect();
    huerfanas.sort();
    huerfanas
}

/// Escribe el documento reconstruido como bytes de un .docx.

pub fn escribir_docx(doc: &DocumentoSalida) -> Result<Vec<u8>, Box<dyn Error>> {
    let ctx = construir_ctx(doc);
    let buffer = Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(buffer);
    let opciones: FileOptions<()> =
        FileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut archivos: Vec<(String, Vec<u8>)> = vec![
        (
            "[Content_Types].xml".to_string(),
            xml_content_types(&ctx).into_bytes(),
        ),
        ("_rels/.rels".to_string(), RELS.to_string().into_bytes()),
        (
            "docProps/core.xml".to_string(),
            xml_core(doc).into_bytes(),
        ),
        ("docProps/app.xml".to_string(), APP.to_string().into_bytes()),
        (
            "word/_rels/document.xml.rels".to_string(),
            xml_document_rels(doc, &ctx).into_bytes(),
        ),
        (
            "word/document.xml".to_string(),
            xml_documento(doc, &ctx).into_bytes(),
        ),
        (
            "word/styles.xml".to_string(),
            xml_styles(
                &fuente_principal(doc),
                ctx.hay_comentarios,
                doc.idioma.as_deref().unwrap_or("es-MX"),
                // (v0.43) En modo limpio el estilo Normal lleva el
                // tamaño de cuerpo medido; en modo fiel, 10 pt.
                if doc.modo == ModoSalida::Limpio && doc.tamano_cuerpo_pt > 0.0 {
                    doc.tamano_cuerpo_pt
                } else {
                    10.0
                },
            )
            .into_bytes(),
        ),
    ];
    if ctx.hay_listas {
        archivos.push((
            "word/numbering.xml".to_string(),
            xml_numbering(&ctx).into_bytes(),
        ));
    }
    if ctx.hay_notas {
        archivos.push((
            "word/footnotes.xml".to_string(),
            xml_footnotes(doc, &ctx).into_bytes(),
        ));
    }
    if ctx.hay_comentarios {
        archivos.push((
            "word/comments.xml".to_string(),
            xml_comments(doc).into_bytes(),
        ));
    }
    if ctx.rel_footer.is_some() {
        archivos.push((
            "word/footer1.xml".to_string(),
            xml_footer(doc, &ctx).into_bytes(),
        ));
    }
    if ctx.rel_footer_par.is_some() {
        archivos.push((
            "word/footer2.xml".to_string(),
            xml_footer_par(doc, &ctx).into_bytes(),
        ));
    }
    if ctx.rel_settings.is_some() {
        archivos.push(("word/settings.xml".to_string(), xml_settings().into_bytes()));
    }
    if ctx.hay_fondo || ctx.hay_encabezado_texto {
        // Un encabezado por sección del cuerpo (header1.xml,
        // header2.xml, ...), cada uno con sus fondos y el texto
        // repetido (v0.56); una sección sin fondos ni texto lleva el
        // encabezado vacío (sin .rels).
        let secciones: Vec<Vec<usize>> = if doc.fondos_seccion.is_empty() {
            vec![(0..doc.fondos.len()).collect()]
        } else {
            doc.fondos_seccion.clone()
        };
        let texto = xml_parrafos_encabezado(doc, &ctx);
        for (k, indices) in secciones.iter().enumerate() {
            let fondos: Vec<&Fondo> =
                indices.iter().filter_map(|i| doc.fondos.get(*i)).collect();
            let nombre = format!("word/header{}.xml", k + 1);
            if fondos.is_empty() && texto.is_empty() {
                archivos.push((nombre, xml_header_vacio().into_bytes()));
            } else {
                archivos.push((nombre, xml_header(&fondos, &texto).into_bytes()));
                if !fondos.is_empty() {
                    archivos.push((
                        format!("word/_rels/header{}.xml.rels", k + 1),
                        xml_header_rels(&fondos, doc).into_bytes(),
                    ));
                }
            }
        }
    }
    if ctx.rel_header_first.is_some() {
        // Encabezado de primera página (v0.56): vacío (portada sin
        // membrete) o con los bloques repetidos que sí están en la
        // página 1.
        archivos.push((
            "word/headerFirst.xml".to_string(),
            xml_header_primera(doc, &ctx).into_bytes(),
        ));
    }
    if ctx.rel_footer_first.is_some() {
        // Pie de primera página (v0.56): vacío o con los pies
        // repetidos que sí están en la página 1.
        archivos.push((
            "word/footerFirst.xml".to_string(),
            xml_footer_primera(doc, &ctx).into_bytes(),
        ));
    }
    for (i, medio) in doc.medios.iter().enumerate() {
        let ext = match medio.formato {
            FormatoImagen::Jpeg => "jpg",
            FormatoImagen::Png => "png",
        };
        archivos.push((format!("word/media/image{}.{}", i, ext), medio.datos.clone()));
    }
    // Auditoría de medios huérfanos (v0.42, punto 9): antes de
    // empaquetar, comprobar que toda parte de media está referenciada
    // desde document.xml, un encabezado o un pie. El resultado se
    // guarda para el reporte de conversión (ver
    // `tomar_imagenes_huerfanas`): es aviso, no fallo — la conversión
    // es usable, pero ninguna imagen debe perderse en silencio.
    let huerfanas = auditar_medios(&archivos);
    if !huerfanas.is_empty() {
        if let Ok(mut g) = MEDIOS_HUERFANOS.lock() {
            *g = huerfanas;
        }
    }
    for (nombre, contenido) in archivos {
        // Validación de salida (v0.15): ninguna parte XML sale sin
        // comprobar; un .docx inválido ya no se escribe nunca.
        if nombre.ends_with(".xml") {
            validar_xml(&nombre, &contenido)?;
        }
        zip.start_file(nombre, opciones)?;
        zip.write_all(&contenido)?;
    }
    let buffer = zip.finish()?;
    Ok(buffer.into_inner())
}

#[cfg(test)]
mod pruebas {
    use super::validar_xml;
    use super::{
        ajustar_ancho_celdas, construir_ctx, formato_numero_titulo, xml_celda,
        xml_nivel_lista, xml_numbering,
    };
    use crate::documento_logico::{Bloque, Celda, DocumentoSalida, Estilo, Lista};
    use crate::lineas::Corrida;

    fn corrida(texto: &str, tamano: f32, color: Option<(u8, u8, u8)>, fuente: &str) -> Corrida {
        Corrida {
            texto: texto.to_string(),
            negrita: false,
            cursiva: false,
            subrayado: false,
            tachado: false,
            vert_align: crate::lineas::VertAlign::Ninguno,
            resaltado: None,
            tamano,
            fuente: fuente.to_string(),
            color,
            enlace: None,
            enlace_interno: None,
            nota_pie: None,
            campo_formulario: None,
            lang: None,
            espaciado_letra_pt: 0.0,
        }
    }

    fn parrafo_texto(corridas: Vec<Corrida>) -> crate::documento_logico::ParrafoTexto {
        crate::documento_logico::ParrafoTexto {
            corridas,
            estilo: crate::documento_logico::Estilo::Normal,
            lista: None,
            centrado: false,
        }
    }

    /// Contorno de rectángulo redondeado como lo aplana el PDF:
    /// lados rectos y arcos de esquina muestreados en polilínea,
    /// cerrado (primer punto repetido al final).
    fn contorno_pastilla(ancho: f32, alto: f32, r: f32) -> Vec<(f32, f32)> {
        let mut pts = Vec::new();
        let esquinas = [
            (ancho - r, r, -90.0_f32),
            (ancho - r, alto - r, 0.0),
            (r, alto - r, 90.0),
            (r, r, 180.0),
        ];
        pts.push((r, 0.0));
        for (cx, cy, ini) in esquinas {
            for i in 0..=24 {
                let a = (ini + 90.0 * i as f32 / 24.0).to_radians();
                pts.push((cx + r * a.cos(), cy + r * a.sin()));
            }
        }
        pts.push(pts[0]);
        pts
    }

    #[test]
    fn pastilla_detecta_su_radio() {
        // (v0.73, R59) Rectángulo redondeado 80×20 con radio 8:
        // la detección devuelve ese radio (±0,3 pt).
        use super::radio_pastilla;
        let mut pts = contorno_pastilla(80.0, 20.0, 8.0);
        pts.pop();
        let r = radio_pastilla(&pts, 80.0, 20.0).expect("pastilla no detectada");
        assert!((r - 8.0).abs() <= 0.3, "radio {r}");
        // Estadio: radio = mitad del alto.
        let mut pts = contorno_pastilla(60.0, 20.0, 10.0);
        pts.pop();
        let r = radio_pastilla(&pts, 60.0, 20.0).expect("estadio no detectado");
        assert!((r - 10.0).abs() <= 0.3, "radio {r}");
    }

    #[test]
    fn pastilla_no_redondea_esquinas_vivas_ni_elipse() {
        // (v0.73, R59) Abstención: rectángulo de esquinas vivas
        // (sin evidencia de arco), elipse y forma en L no son
        // pastillas y siguen como forma libre.
        use super::radio_pastilla;
        let rect: Vec<(f32, f32)> = (0..=20)
            .map(|i| (i as f32 * 4.0, 0.0))
            .chain((1..=5).map(|i| (80.0, i as f32 * 4.0)))
            .chain((0..20).rev().map(|i| (i as f32 * 4.0, 20.0)))
            .chain((1..5).rev().map(|i| (0.0, i as f32 * 4.0)))
            .collect();
        assert!(radio_pastilla(&rect, 80.0, 20.0).is_none());
        let elipse: Vec<(f32, f32)> = (0..72)
            .map(|i| {
                let a = (i as f32 * 5.0).to_radians();
                (40.0 + 40.0 * a.cos(), 10.0 + 10.0 * a.sin())
            })
            .collect();
        assert!(radio_pastilla(&elipse, 80.0, 20.0).is_none());
        let ele = vec![
            (0.0, 0.0), (80.0, 0.0), (80.0, 8.0), (30.0, 8.0),
            (30.0, 20.0), (0.0, 20.0), (10.0, 10.0), (20.0, 4.0),
            (40.0, 4.0), (60.0, 4.0), (15.0, 15.0), (5.0, 18.0),
        ];
        assert!(radio_pastilla(&ele, 80.0, 20.0).is_none());
    }

    #[test]
    fn pastilla_con_nombre_largo_sale_con_arcos_y_sin_partir() {
        // (v0.74, R69; antes R59 custGeom con arcos) La pastilla
        // con su nombre dentro sale como preset roundRect con su
        // ajuste de radio y wrap="none" para que el nombre largo
        // no se parta en dos renglones.
        use super::xml_forma_grafico;
        use crate::pdf_entrada::FormaNativa;
        let pts = contorno_pastilla(90.0, 18.0, 9.0);
        let xml = xml_forma_grafico(
            FormaNativa::Libre, 90.0, 18.0, 90.0, 18.0, 1.0,
            (0, 0, 0), Some((227, 236, 255)), true, &[pts], 7,
            "<w:p><w:r><w:t>Nombre Muy Largo De Ejemplo</w:t></w:r></w:p>",
            false, None,
        );
        assert!(xml.contains("<a:prstGeom prst=\"roundRect\">"), "{xml}");
        assert!(xml.contains("name=\"adj\" fmla=\"val 50000\""), "{xml}");
        assert!(!xml.contains("<a:custGeom>"), "{xml}");
        assert!(xml.contains("wrap=\"none\""), "{xml}");
        assert!(xml.contains("Nombre Muy Largo De Ejemplo"), "{xml}");
    }

    #[test]
    fn r145_redondeado_normal_conserva_su_radio() {
        // (v0.94, R145) Redondeado normal 240×80 radio 12 clasificado
        // Rectangulo: sale roundRect con adj = 12/80 = 15000, no
        // rect. El de esquinas vivas (4 puntos) sigue rect.
        use super::xml_forma_grafico;
        use crate::pdf_entrada::FormaNativa;
        let pts = contorno_pastilla(240.0, 80.0, 12.0);
        let xml = xml_forma_grafico(
            FormaNativa::Rectangulo, 240.0, 80.0, 240.0, 80.0, 1.5,
            (0, 0, 153), Some((217, 230, 255)), true, &[pts], 31,
            "<w:p><w:r><w:t>Panel</w:t></w:r></w:p>", false, None,
        );
        assert!(xml.contains("<a:prstGeom prst=\"roundRect\">"), "{xml}");
        assert!(xml.contains("name=\"adj\" fmla=\"val 15000\""), "{xml}");
        assert!(!xml.contains("wrap=\"none\""), "{xml}");
        let viva = vec![vec![
            (0.0, 0.0), (240.0, 0.0), (240.0, 80.0), (0.0, 80.0), (0.0, 0.0),
        ]];
        let xml = xml_forma_grafico(
            FormaNativa::Rectangulo, 240.0, 80.0, 240.0, 80.0, 1.5,
            (0, 0, 0), Some((255, 230, 204)), true, &viva, 32,
            "", false, None,
        );
        assert!(xml.contains("<a:prstGeom prst=\"rect\">"), "{xml}");
    }

    #[test]
    fn preset_con_holgura_centra_sin_spautofit() {
        // (v0.84, R115) Elipse alta con una línea: sin spAutoFit
        // (se encogía al texto) y anchor="ctr". Sin holgura, el
        // spAutoFit de R14e se queda.
        use super::xml_forma_grafico;
        use crate::pdf_entrada::FormaNativa;
        let contenido = "<w:p><w:pPr><w:spacing w:before=\"0\"/></w:pPr><w:r><w:rPr><w:sz w:val=\"22\"/></w:rPr><w:t>Novedades</w:t></w:r></w:p>";
        let alta = xml_forma_grafico(
            FormaNativa::Elipse, 202.0, 56.0, 202.0, 56.0, 1.0,
            (0, 0, 0), Some((123, 30, 58)), false, &[], 21,
            contenido, false, None,
        );
        assert!(!alta.contains("spAutoFit"), "{alta}");
        assert!(alta.contains("anchor=\"ctr\""), "{alta}");
        let justa = xml_forma_grafico(
            FormaNativa::Elipse, 202.0, 20.0, 202.0, 20.0, 1.0,
            (0, 0, 0), Some((123, 30, 58)), false, &[], 22,
            contenido, false, None,
        );
        assert!(justa.contains("spAutoFit"), "{justa}");
    }

    #[test]
    fn trazo_punteado_emite_prst_dash() {
        // (v0.76, R78) El patrón del operador d del PDF sale
        // como prstDash en la línea de la forma; sin patrón, no.
        use super::xml_forma_grafico;
        use crate::pdf_entrada::FormaNativa;
        let pts = vec![vec![(0.0, 0.0), (80.0, 0.0)]];
        let con = xml_forma_grafico(
            FormaNativa::Libre, 80.0, 2.0, 80.0, 2.0, 1.0,
            (0, 0, 0), None, true, &pts, 11, "", false, Some((6.0, 3.0)),
        );
        assert!(con.contains("<a:prstDash val=\"dash\"/>"), "{con}");
        let sin = xml_forma_grafico(
            FormaNativa::Libre, 80.0, 2.0, 80.0, 2.0, 1.0,
            (0, 0, 0), None, true, &pts, 12, "", false, None,
        );
        assert!(!sin.contains("prstDash"), "{sin}");
    }

    #[test]
    fn libre_no_pastilla_con_texto_no_lleva_wrap_none() {
        // (v0.73, R61) Solo la pastilla lleva wrap="none": otra
        // forma libre con texto conserva el bodyPr de R58, y su
        // rectángulo de texto también va con guías (R60).
        use super::xml_forma_grafico;
        use crate::pdf_entrada::FormaNativa;
        let rombo = vec![vec![
            (40.0, 0.0), (80.0, 10.0), (40.0, 20.0), (0.0, 10.0), (40.0, 0.0),
        ]];
        let xml = xml_forma_grafico(
            FormaNativa::Libre, 80.0, 20.0, 80.0, 20.0, 1.0,
            (0, 0, 0), Some((255, 255, 255)), true, &rombo, 8,
            "<w:p><w:r><w:t>Rombo</w:t></w:r></w:p>", false, None,
        );
        assert!(!xml.contains("wrap=\"none\""), "{xml}");
        // (v0.74, R69) El rombo exacto sale como preset diamond.
        assert!(xml.contains("<a:prstGeom prst=\"diamond\">"), "{xml}");
        assert!(xml.contains("Rombo"), "{xml}");
    }

    #[test]
    fn r69_preset_contorno_rombo_triangulo_y_abstencion() {
        use super::preset_contorno;
        // Rombo con puntos intermedios en los lados.
        let rombo = vec![
            (40.0, 0.0), (60.0, 5.0), (80.0, 10.0), (60.0, 15.0),
            (40.0, 20.0), (20.0, 15.0), (0.0, 10.0), (20.0, 5.0),
        ];
        assert!(preset_contorno(&rombo, 80.0, 20.0)
            .unwrap()
            .contains("diamond"));
        // Triángulo con ápice desplazado: adj = fracción del ápice.
        let tri = vec![(20.0, 0.0), (80.0, 40.0), (0.0, 40.0)];
        let g = preset_contorno(&tri, 80.0, 40.0).unwrap();
        assert!(g.contains("triangle") && g.contains("val 25000"), "{g}");
        // Cuadrilátero irregular y pentágono: forma libre.
        let irregular = vec![(10.0, 0.0), (80.0, 5.0), (70.0, 20.0), (0.0, 15.0)];
        assert!(preset_contorno(&irregular, 80.0, 20.0).is_none());
        let penta = vec![
            (40.0, 0.0), (80.0, 15.0), (65.0, 40.0), (15.0, 40.0), (0.0, 15.0),
        ];
        assert!(preset_contorno(&penta, 80.0, 40.0).is_none());
    }

    #[test]
    fn anillo_de_dos_contornos_sale_como_trazo() {
        // (v0.73, R62) Borde grueso como relleno entre dos
        // contornos: un solo camino, sin relleno y con trazo del
        // color del relleno; con trazo previo no se toca.
        use super::xml_forma_grafico;
        use crate::pdf_entrada::FormaNativa;
        let fuera = contorno_pastilla(84.0, 24.0, 10.0);
        let dentro: Vec<(f32, f32)> = contorno_pastilla(80.0, 20.0, 8.0)
            .iter()
            .map(|&(x, y)| (x + 2.0, y + 2.0))
            .collect();
        let xml = xml_forma_grafico(
            FormaNativa::Libre, 84.0, 24.0, 84.0, 24.0, 0.5,
            (0, 0, 0), Some((200, 30, 30)), false,
            &[fuera.clone(), dentro.clone()], 9, "", false, None,
        );
        assert_eq!(xml.matches("<a:path ").count(), 1, "{xml}");
        assert!(xml.contains("<a:noFill/>"), "{xml}");
        assert!(xml.contains("val=\"C81E1E\"") && xml.contains("<a:ln w="), "{xml}");
        let con_trazo = xml_forma_grafico(
            FormaNativa::Libre, 84.0, 24.0, 84.0, 24.0, 0.5,
            (0, 0, 0), Some((200, 30, 30)), true,
            &[fuera, dentro], 10, "", false, None,
        );
        assert_eq!(con_trazo.matches("<a:path ").count(), 2, "{con_trazo}");
    }

    #[test]
    fn cuadro_negro_con_texto_oscuro_es_fondo_mal_leido() {
        // (v0.61, R14) Panel verde/melocotón leído como negro con su
        // texto negro dentro: fondo mal leído, sin relleno.
        use super::cuadro_negro_es_fondo_mal_leido;
        let pars = vec![parrafo_texto(vec![
            corrida("CISs classically refer to ON", 9.0, None, "Times"),
            corrida(" texto rojo oscuro", 9.0, Some((120, 0, 0)), "Times"),
        ])];
        assert!(cuadro_negro_es_fondo_mal_leido(&pars));
    }

    #[test]
    fn cuadro_negro_con_texto_claro_conserva_su_negro() {
        // Panel negro real (texto blanco): el negro se conserva.
        use super::cuadro_negro_es_fondo_mal_leido;
        let pars = vec![parrafo_texto(vec![
            corrida("Título blanco", 12.0, Some((255, 255, 255)), "Arial"),
        ])];
        assert!(!cuadro_negro_es_fondo_mal_leido(&pars));
    }

    #[test]
    fn cuadro_negro_vacio_conserva_su_negro() {
        // Caja vacía: elemento de diseño, no texto tapado.
        use super::cuadro_negro_es_fondo_mal_leido;
        let pars = vec![parrafo_texto(vec![corrida("   ", 9.0, None, "Times")])];
        assert!(!cuadro_negro_es_fondo_mal_leido(&pars));
        assert!(!cuadro_negro_es_fondo_mal_leido(&[]));
    }

    #[test]
    fn xml_valido_pasa() {
        assert!(validar_xml("a.xml", b"<w:p><w:r><w:t>hola</w:t></w:r></w:p>").is_ok());
    }

    #[test]
    fn xml_desbalanceado_falla() {
        assert!(validar_xml("a.xml", b"<w:p><w:r></w:p>").is_err());
    }

    #[test]
    fn byte_de_control_falla() {
        let mut malo = b"<w:p><w:t>hola".to_vec();
        malo.push(0x0E);
        malo.extend_from_slice(b"</w:t></w:p>");
        assert!(validar_xml("a.xml", &malo).is_err());
    }

    #[test]
    fn numbering_con_override_por_nivel_es_xml_valido() {
        // (v0.60, R13) Regresión: el <w:num> con lvlOverride por
        // nivel (lista que empieza en 3. con sub-nivel en 3.2.) debe
        // ser XML bien formado — sin la barra de
        // <w:abstractNumId .../> el Cosmos rompía con E010.
        fn item_lista(num_id: u32, nivel: u32, inicios: [Option<u32>; 3]) -> Bloque {
            Bloque::Parrafo {
                corridas: vec![],
                estilo: Estilo::Normal,
                lista: Some(Lista {
                    num_id,
                    nivel,
                    inicios,
                    sangria_texto_pt: -1.0,
                    colgante_pt: -1.0,
                    vineta: None,
                }),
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
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![
            item_lista(2, 0, [Some(3), None, None]),
            item_lista(2, 1, [None, Some(2), None]),
        ];
        let ctx = construir_ctx(&doc);
        let xml = xml_numbering(&ctx);
        assert!(
            validar_xml("numbering.xml", xml.as_bytes()).is_ok(),
            "numbering con overrides debe ser válido: {}",
            xml
        );
        assert!(
            xml.contains(
                "<w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"3\"/></w:lvlOverride>"
            ),
            "override del nivel 0: {}",
            xml
        );
        assert!(
            xml.contains(
                "<w:lvlOverride w:ilvl=\"1\"><w:startOverride w:val=\"2\"/></w:lvlOverride>"
            ),
            "override del nivel 1: {}",
            xml
        );
        assert!(
            xml.contains("<w:lvlText w:val=\"%1.%2.\"/>"),
            "lvlText compuesto del nivel 1: {}",
            xml
        );
    }

    #[test]
    fn tabulador_y_salto_pasan() {
        assert!(validar_xml("a.xml", b"<w:p><w:t>hola\tmundo\n</w:t></w:p>").is_ok());
    }

    #[test]
    fn formato_numero_titulo_toma_la_corrida_dominante() {
        // (v0.37) El número del capítulo hereda el formato de la
        // corrida con más texto, no de la primera ni de la última.
        let corridas = vec![
            corrida("47. ", 28.5, Some((0, 0, 0)), "Frutiger"),
            corrida("El germen de las galaxias", 28.5, Some((0x98, 0xA7, 0xDA)), "Frutiger"),
        ];
        let (color, sz, fuente) = formato_numero_titulo(&corridas).unwrap();
        assert_eq!(color, Some("98A7DA".to_string()));
        assert_eq!(sz, 57);
        assert_eq!(fuente, "Frutiger");
    }

    #[test]
    fn formato_numero_titulo_sin_texto_es_none() {
        assert!(formato_numero_titulo(&[]).is_none());
        assert!(formato_numero_titulo(&[corrida("   ", 28.5, None, "")]).is_none());
    }

    fn celda_texto(texto: &str, vano_pt: f32) -> Celda {
        Celda {
            lineas: vec![vec![corrida(texto, 9.5, None, "")]],
            grid_span: 1,
            v_merge: crate::documento_logico::VMerge::Ninguno,
            sombreado: None,
            centrado: false,
            alineacion: crate::documento_logico::AlineacionCelda::Izquierda,
            lineas_x: vec![(0.0, vano_pt)],
            lineas_y: vec![0.0],
            fin_x: vano_pt,
            sin_bordes: false,
            es_pie: false,
            sangria_izquierda_pt: 0.0,
        }
    }

    #[test]
    fn celda_pie_lleva_sangria_medida_sin_centrar() {
        // (v0.49, W2) La tabla estelar del Cosmos: el pie «Figura
        // 23.5. ...» es texto blanco sobre el panel azul y su texto
        // es casi simétrico dentro de su columna (márgenes 8,8 /
        // 6,0), así que sin esta regla salía centrado y, al escalar
        // la tabla, empezaba a la izquierda del borde del panel y la
        // «n» de «negras» quedaba sobre blanco, invisible. La celda
        // de pie sale a la izquierda con su sangría medida (8,8 pt
        // → w:left=176 twips) y sin jc=center; una celda normal sin
        // sangría no lleva w:ind.
        let mut celda = celda_texto("negras, correspondientes a los elementos que", 153.8);
        celda.es_pie = true;
        celda.centrado = false;
        celda.sangria_izquierda_pt = 8.78;
        let doc = DocumentoSalida::default();
        let ctx = construir_ctx(&doc);
        let xml = xml_celda(&celda, 3274, &ctx, false, 0);
        assert!(
            xml.contains("<w:ind w:left=\"176\"/>"),
            "la celda de pie debe llevar su sangría medida: {}",
            xml
        );
        assert!(
            !xml.contains("jc w:val=\"center\""),
            "el pie no se centra: {}",
            xml
        );
        let normal = celda_texto("foo", 20.0);
        let xml_normal = xml_celda(&normal, 3274, &ctx, false, 0);
        assert!(
            !xml_normal.contains("<w:ind "),
            "una celda sin sangría no lleva w:ind: {}",
            xml_normal
        );
    }

    #[test]
    fn r139_parrafo_arabe_lleva_rtl_y_bidi() {
        // (v0.90, R139) La corrida RTL pura lleva w:rtl y el
        // párrafo mayoritariamente RTL lleva w:bidi; el latino no
        // lleva ninguno.
        use super::xml_texto_dentro;
        let doc = DocumentoSalida::default();
        let ctx = construir_ctx(&doc);
        let arabe = parrafo_texto(vec![corrida("السلام عليكم", 12.0, None, "")]);
        let xml = xml_texto_dentro(&[arabe], &ctx);
        assert!(xml.contains("<w:rtl/>"), "{xml}");
        assert!(xml.contains("<w:bidi/>"), "{xml}");
        assert!(validar_xml("document.xml", xml.as_bytes()).is_ok(), "{xml}");
        let latino = parrafo_texto(vec![corrida("Hola mundo", 12.0, None, "")]);
        let xml = xml_texto_dentro(&[latino], &ctx);
        assert!(!xml.contains("<w:rtl/>"), "{xml}");
        assert!(!xml.contains("<w:bidi/>"), "{xml}");
    }

    #[test]
    fn celda_titulo_estrecha_se_ensancha_con_holgura() {
        // (v0.43, punto 5) La boleta de primaria: título en una celda
        // de 28.3 pt (rejilla [28.3, 205.8, 137.4]) que necesita ~57 pt
        // su palabra más larga. La columna se ensancha con holgura de
        // las vecinas, el total no cambia y el layout sigue fixed.
        let filas = vec![vec![
            celda_texto("SISTEMA EDUCATIVO NACIONAL", 150.0),
            celda_texto("foo", 20.0),
            celda_texto("bar", 20.0),
        ]];
        let (anchos, auto_layout, sangria, _) = ajustar_ancho_celdas(
            &[28.3, 205.8, 137.4],
            &None,
            &None,
            &filas,
            184.0,
            570.0,
        );
        assert!(!auto_layout, "anchos={:?}", anchos);
        assert!(
            anchos[0] >= 70.0,
            "la columna del título debe llegar a su palabra más larga (con margen de sustituta): {:?}",
            anchos
        );
        let total: f32 = anchos.iter().sum();
        assert!((total - 371.5).abs() < 0.01, "total={}", total);
        assert!(
            (sangria - 184.0).abs() < 0.01,
            "sin crecimiento la sangría no se mueve: {}",
            sangria
        );
    }

    #[test]
    fn celda_sin_holgura_pasa_a_layout_auto() {
        // Sin columna con holgura, la tabla sale con tblLayout auto
        // en vez de fixed con desbordamiento conocido.
        let filas = vec![vec![
            celda_texto("SISTEMA EDUCATIVO NACIONAL", 150.0),
            celda_texto("SUPERCALIFRAGILISTICO", 100.0),
        ]];
        let (_, auto_layout, _, _) =
            ajustar_ancho_celdas(&[28.3, 30.0], &None, &None, &filas, 0.0, 100.0);
        assert!(auto_layout);
    }

    #[test]
    fn celda_grave_crece_solo_en_su_hueco_y_no_mueve_la_sangria() {
        // (v0.43, punto D) La tabla del título de la boleta, pp. 7–12:
        // rejilla [87.1, 205.8, 78.7], sangría 184 pt, útil 570 pt.
        // El título necesita 147 × 1.35 = 198.5 pt; la holgura de la
        // vecina (30.3 pt) y el hueco derecho (14.5 pt) lo dejan en
        // 131.9 pt y el resto sale con tblLayout auto (último
        // recurso). La vecina conserva su renglón (175.5 pt) y la
        // sangría no se mueve en el ajuste.
        let filas = vec![vec![
            celda_texto("SISTEMA EDUCATIVO NACIONAL", 147.0),
            celda_texto("(ENTIDAD FEDERATIVA)", 130.0),
            celda_texto(
                "LOGOTIPO DE LA SECRETARÍA O INSTITUTO DE EDUCACIÓN DEL ESTADO",
                72.0,
            ),
        ]];
        let (anchos, auto_layout, sangria, _) = ajustar_ancho_celdas(
            &[87.1, 205.8, 78.7],
            &None,
            &None,
            &filas,
            184.0,
            570.0,
        );
        assert!(auto_layout, "el déficit que queda va a auto: {:?}", anchos);
        assert!(
            (anchos[0] - 131.85).abs() < 0.6,
            "col título={:?}",
            anchos
        );
        assert!(
            (anchos[1] - 175.5).abs() < 0.6,
            "col entidad={:?}",
            anchos
        );
        let total: f32 = anchos.iter().sum();
        assert!((total - 386.0).abs() < 1.0, "total={}", total);
        assert!((sangria - 184.0).abs() < 0.01, "sangria={}", sangria);
    }

    #[test]
    fn tabla_numerica_sin_desbordamiento_no_se_toca() {
        let filas = vec![vec![
            celda_texto("123", 20.0),
            celda_texto("456", 20.0),
        ]];
        let (anchos, auto_layout, _, _) =
            ajustar_ancho_celdas(&[100.0, 100.0], &None, &None, &filas, 0.0, 570.0);
        assert!(!auto_layout);
        assert!((anchos[0] - 100.0).abs() < 0.01, "{:?}", anchos);
        assert!((anchos[1] - 100.0).abs() < 0.01, "{:?}", anchos);
    }

    #[test]
    fn nivel_lista_con_formato_lleva_color_y_tamano() {
        // (v0.37) El nivel del número de capítulo lleva el rPr del
        // título; sin formato no lleva rPr (comportamiento anterior).
        let formato = (Some("98A7DA".to_string()), 57u32, "Frutiger".to_string());
        let xml = xml_nivel_lista(0, true, Some(&formato), None);
        assert!(xml.contains(r#"<w:color w:val="98A7DA"/>"#), "{xml}");
        assert!(xml.contains(r#"<w:sz w:val="57"/>"#), "{xml}");
        assert!(xml.contains("Frutiger"), "{xml}");
        let xml_sin = xml_nivel_lista(0, true, None, None);
        assert!(!xml_sin.contains("<w:rPr>"), "{xml_sin}");
    }

    #[test]
    fn nivel_lista_vineta_sin_symbol_hereda_la_fuente() {
        // (v0.42) La viñeta «•» (U+2022) con fuente Symbol salía mal
        // o ausente: Symbol no tiene ese carácter. Sin rPr la viñeta
        // hereda la fuente del párrafo de la lista.
        for ilvl in 0..3 {
            let xml = xml_nivel_lista(ilvl, false, None, None);
            assert!(!xml.contains("Symbol"), "{xml}");
            assert!(!xml.contains("<w:rPr>"), "{xml}");
        }
        let xml0 = xml_nivel_lista(0, false, None, None);
        assert!(xml0.contains("lvlText w:val=\"•\""), "{xml0}");
        assert!(xml0.contains("numFmt w:val=\"bullet\""), "{xml0}");
        // La lista numerada no se toca.
        let xml_num = xml_nivel_lista(0, true, None, None);
        assert!(xml_num.contains("numFmt w:val=\"decimal\""), "{xml_num}");
    }

    #[test]
    fn pg_num_type_folios_medidos() {
        // (v0.42) Sin /PageLabels, el pgNumType sale del folio
        // impreso medido: folios del Cosmos (13, 15, 17, 18...) con
        // desfase modal +5.
        use super::{inicio_pagina_folio, xml_pg_num_type};
        let folios = vec![
            (10, 13),
            (11, 15),
            (12, 17),
            (13, 18),
            (14, 19),
            (15, 20),
        ];
        let sin_etiquetas: Vec<crate::pdf_entrada::RangoEtiqueta> = Vec::new();
        // Antes de la primera página con folio no se numera.
        assert_eq!(inicio_pagina_folio(&folios, 5, 5), None);
        assert_eq!(xml_pg_num_type(&sin_etiquetas, 5, &folios, 5), "");
        // La sección que empieza en una página con folio medido toma
        // ese folio, no la página + desfase (pág. 11 del PDF: folio
        // 15, no 16).
        assert_eq!(inicio_pagina_folio(&folios, 5, 11), Some(15));
        assert_eq!(
            xml_pg_num_type(&sin_etiquetas, 11, &folios, 5),
            "<w:pgNumType w:fmt=\"decimal\" w:start=\"15\"/>"
        );
        assert_eq!(
            xml_pg_num_type(&sin_etiquetas, 10, &folios, 5),
            "<w:pgNumType w:fmt=\"decimal\" w:start=\"13\"/>"
        );
        // Sin folio medido en la página, página + desfase modal.
        assert_eq!(inicio_pagina_folio(&folios, 5, 20), Some(25));
        // Sin desfase no se toca la numeración.
        assert_eq!(xml_pg_num_type(&sin_etiquetas, 11, &folios, 0), "");
        // Un folio medido muy desviado del desfase modal no se usa
        // (medida espuria): se usa página + desfase.
        let raros = vec![(10, 13), (11, 99), (12, 17)];
        assert_eq!(inicio_pagina_folio(&raros, 5, 11), Some(16));
    }

    #[test]
    fn inicio_primer_reinicio_se_ancla_en_el_primer_folio() {
        // (v0.42) El primer reinicio visible (nextPage) se ancla en
        // el desfase del PRIMER folio medido, no en el modal: el
        // Cosmos trae +2 en la primera página con folio (13 en la
        // pág. 11 expandida) y +4 de moda. La sección del
        // frontispicio empieza en la pág. 2: start 4 (2 + 2), que es
        // lo que hace que el pie marque 15 donde el libro dice 15.
        use super::inicio_primer_reinicio;
        let folios = vec![
            (11, 13),
            (12, 15),
            (13, 17),
            (14, 18),
            (15, 19),
        ];
        assert_eq!(inicio_primer_reinicio(2, &folios), Some(4));
        // La portada (pág. 1) saldría 3.
        assert_eq!(inicio_primer_reinicio(1, &folios), Some(3));
        // Una sección que ya empieza tras el primer folio no usa
        // este anclaje: ahí vale el folio medido o el desfase modal.
        assert_eq!(inicio_primer_reinicio(11, &folios), None);
        assert_eq!(inicio_primer_reinicio(20, &folios), None);
        // Sin folios medidos no hay reinicio.
        let vacios: Vec<(u32, u32)> = Vec::new();
        assert_eq!(inicio_primer_reinicio(2, &vacios), None);
        // Sin desfase (folio == página) tampoco.
        let sin_desfase = vec![(10, 10), (11, 11)];
        assert_eq!(inicio_primer_reinicio(2, &sin_desfase), None);
    }

    #[test]
    fn pg_num_type_etiquetas_mandan_sobre_folios() {
        // (v0.42) Con /PageLabels, el comportamiento anterior no
        // cambia: las etiquetas mandan sobre los folios medidos.
        use super::xml_pg_num_type;
        let etiquetas = vec![crate::pdf_entrada::RangoEtiqueta {
            pagina: 1,
            etiqueta: "i".to_string(),
            estilo: "r".to_string(),
            inicio: 1,
            prefijo: String::new(),
        }];
        let folios = vec![(10, 13), (11, 15)];
        assert_eq!(
            xml_pg_num_type(&etiquetas, 5, &folios, 5),
            "<w:pgNumType w:fmt=\"lowerRoman\" w:start=\"5\"/>"
        );
    }

    #[test]
    fn ancho_columna_numero_cabe_17() {
        // (v0.37) La columna de números del índice debe caber "17"
        // a 10,5 pt: 2×0,6×10,5 + 12 pt = 24,6 pt = 492 dxa (antes
        // era 392 dxa y se partía en "1"+"7").
        use super::{ancho_columna_numero_dxa, es_numero_corto};
        use crate::documento_logico::Celda;
        assert!(es_numero_corto("17"));
        assert!(!es_numero_corto("17a"));
        assert!(!es_numero_corto(""));
        let mut celda = Celda::vacia();
        celda.lineas = vec![vec![corrida("17", 10.5, Some((0x2F, 0x33, 0x3C)), "Frutiger")]];
        let celdas = vec![&celda];
        assert_eq!(ancho_columna_numero_dxa(&celdas), Some(492));
    }

    #[test]
    fn ancho_columna_numero_rechaza_texto() {
        // (v0.37) Una columna con texto que no es número no se toca.
        use super::ancho_columna_numero_dxa;
        use crate::documento_logico::Celda;
        let mut celda = Celda::vacia();
        celda.lineas = vec![vec![corrida("Presentación", 10.5, None, "Frutiger")]];
        let celdas = vec![&celda];
        assert_eq!(ancho_columna_numero_dxa(&celdas), None);
    }

    #[test]
    fn partir_linea_indice_parte_numero_final() {
        // (v0.37) Una entrada de índice se parte por el número final.
        use super::partir_linea_indice;
        let linea = vec![corrida(
            "1. Introducción. Un viaje por el Cosmos a la velocidad de la luz . . 19",
            10.5,
            Some((0x2F, 0x33, 0x3C)),
            "Frutiger",
        )];
        let (titulo, numero) = partir_linea_indice(&linea).unwrap();
        let t: String = titulo.iter().map(|c| c.texto.as_str()).collect();
        let n: String = numero.iter().map(|c| c.texto.as_str()).collect();
        assert!(t.contains(". ."), "{t}");
        assert!(t.contains("Introducción"), "{t}");
        assert_eq!(n, "19");
    }

    #[test]
    fn partir_linea_indice_sin_puntos_es_none() {
        // (v0.37) Sin puntos guía no es una entrada de índice.
        use super::partir_linea_indice;
        let linea = vec![corrida("Capítulo 19", 10.5, None, "Frutiger")];
        assert!(partir_linea_indice(&linea).is_none());
        let linea2 = vec![corrida("Texto sin número", 10.5, None, "Frutiger")];
        assert!(partir_linea_indice(&linea2).is_none());
    }

    #[test]
    fn r84_punteada_de_rectangulos_fila_y_perimetro() {
        use super::punteada_de_rectangulos;
        let rect = |x: f32, y: f32, w: f32, h: f32| {
            vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
        };
        // Fila: 20 rectángulos 3×1,5 con hueco 4.
        let fila: Vec<_> = (0..20).map(|i| rect(i as f32 * 7.0, 0.0, 3.0, 1.5)).collect();
        let (es_rect, trazo, hueco, grosor) =
            punteada_de_rectangulos(&fila, 140.0, 1.5).expect("fila punteada");
        assert!(!es_rect && (trazo - 3.0).abs() < 0.01 && (hueco - 4.0).abs() < 0.01 && (grosor - 1.5).abs() < 0.01);
        // Perímetro de recuadro 100×60.
        let mut per = Vec::new();
        for i in 0..12 {
            per.push(rect(i as f32 * 8.0, 0.0, 4.0, 2.0));
            per.push(rect(i as f32 * 8.0, 58.0, 4.0, 2.0));
        }
        for i in 1..7 {
            per.push(rect(0.0, i as f32 * 8.0, 2.0, 4.0));
            per.push(rect(98.0, i as f32 * 8.0, 2.0, 4.0));
        }
        let (es_rect, ..) = punteada_de_rectangulos(&per, 100.0, 60.0).expect("perímetro");
        assert!(es_rect);
        // Pocos rectángulos o grandes: no es punteada.
        assert!(punteada_de_rectangulos(&fila[..5], 35.0, 1.5).is_none());
        let grandes: Vec<_> = (0..10).map(|i| rect(i as f32 * 20.0, 0.0, 15.0, 15.0)).collect();
        assert!(punteada_de_rectangulos(&grandes, 200.0, 15.0).is_none());
    }

    #[test]
    fn espaciado_repetido_sin_herencia_del_normal() {
        // (v0.56) El pie de primaria (5 pt) lleva línea exacta de
        // 6 pt (120 twips) y antes/después 0: sin el espaciado
        // explícito hereda el after=120 del Normal y LibreOffice
        // recorta el cuerpo en cada página (15 → 21 pp).
        use super::espaciado_repetido;
        let e = espaciado_repetido(5.0);
        assert!(e.contains("w:before=\"0\""), "{e}");
        assert!(e.contains("w:after=\"0\""), "{e}");
        assert!(e.contains("w:line=\"120\""), "{e}");
        assert!(e.contains("w:lineRule=\"exact\""), "{e}");
        let e11 = espaciado_repetido(11.0);
        assert!(e11.contains("w:line=\"264\""), "{e11}");
        // (v0.77, R80) Sin tamaño: portador mínimo de 1 pt, no
        // hereda la línea del Normal ni empuja el cuerpo.
        let e0 = espaciado_repetido(0.0);
        assert!(e0.contains("w:line=\"20\""), "{e0}");
        assert!(e0.contains("w:lineRule=\"exact\""), "{e0}");
        assert!(e0.contains("w:after=\"0\""), "{e0}");
    }

    #[test]
    fn partir_linea_indice_fila_estadistica_es_none() {
        // (v0.37, corrección) Una fila de tabla estadística con líder
        // de puntos y valores numéricos no es una entrada de índice:
        // ni el decimal final ("3,388.8") ni los valores entre el
        // líder y el final ("44,45,72 ...") se parten.
        use super::partir_linea_indice;
        let fila = vec![corrida(
            "Retail and food services, total ...... 44,45,72 2,054.6 2,372.8 3,388.8",
            10.5,
            None,
            "Frutiger",
        )];
        assert!(partir_linea_indice(&fila).is_none());
        let decimal = vec![corrida("Total ...... 3,388.8", 10.5, None, "Frutiger")];
        assert!(partir_linea_indice(&decimal).is_none());
        let miles = vec![corrida("Total ...... 44,45,72", 10.5, None, "Frutiger")];
        assert!(partir_linea_indice(&miles).is_none());
        // En cambio, la entrada de índice real sí se parte.
        let indice = vec![corrida(
            "1. Introducción. Un viaje por el Cosmos a la velocidad de la luz . . 19",
            10.5,
            None,
            "Frutiger",
        )];
        assert!(partir_linea_indice(&indice).is_some());
    }

    #[test]
    fn partir_fila_indice_parte_celda_combinada() {
        // (v0.37) Una fila de una sola celda combinada (gridSpan=2)
        // con entrada de índice se parte en título | número.
        use super::partir_fila_indice;
        use crate::documento_logico::Celda;
        let mut celda = Celda::vacia();
        celda.grid_span = 2;
        celda.lineas = vec![vec![corrida(
            "1. Introducción. Un viaje por el Cosmos a la velocidad de la luz . . 19",
            10.5,
            Some((0x2F, 0x33, 0x3C)),
            "Frutiger",
        )]];
        let fila = vec![celda];
        let partida = partir_fila_indice(&fila, 2).unwrap();
        assert_eq!(partida.len(), 2);
        assert_eq!(partida[0].grid_span, 1);
        assert_eq!(partida[1].grid_span, 1);
        let n: String = partida[1].lineas[0]
            .iter()
            .map(|c| c.texto.as_str())
            .collect();
        assert_eq!(n, "19");
    }
}

#[cfg(test)]
mod pruebas_portadores {
    use super::*;
    use crate::documento_logico::DocumentoSalida;
    use crate::pdf_entrada::FormaNativa;

    fn forma_anclada(x: f32) -> Bloque {
        Bloque::Forma {
            forma: FormaNativa::Rectangulo,
            x_pt: x,
            y_pt: 10.0,
            ancho_pt: 2.0,
            alto_pt: 20.0,
            grosor_pt: 0.0,
            color_trazo: (0, 0, 0),
            color_relleno: Some((0, 0, 0)),
            con_trazo: false,
            anclado: true,
            detras: false,
            ancla_parrafo: false,
            rect_original: None,
            polilineas: vec![],
            espacio_antes_pt: 0.0,
            texto_dentro: Vec::new(),
            de_racimo: false,
        punteado: None,
        }
    }

    fn dibujo_anclado(x: f32) -> Bloque {
        Bloque::Dibujo {
            medio: 0,
            x_pt: x,
            y_pt: 10.0,
            ancho_pt: 10.0,
            alto_pt: 10.0,
            anclado: true,
            ancla_parrafo: false,
            espacio_antes_pt: 0.0,
        }
    }

    fn parrafo_vacio() -> Bloque {
        Bloque::Parrafo {
            corridas: vec![],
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

    #[test]
    fn racha_de_portadores_en_un_solo_parrafo() {
        // (v0.39, ítem 4) Tres portadores seguidos (2 formas + 1
        // dibujo) van en un solo párrafo con 3 anclajes; el portador
        // suelto tras un párrafo de texto sigue solo.
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![
            forma_anclada(10.0),
            forma_anclada(14.0),
            dibujo_anclado(20.0),
            parrafo_vacio(),
            forma_anclada(30.0),
        ];
        let ctx = construir_ctx(&doc);
        let xml = xml_documento(&doc, &ctx);
        assert_eq!(xml.matches("<wp:anchor").count(), 4);
        // Párrafos portadores: 1 fusionado (3 dibujos) + 1 suelto.
        let portadores = xml.matches("<w:p>").count();
        assert_eq!(portadores, 3, "xml={}", &xml[..xml.len().min(600)]);
    }

    fn imagen_anclada(x: f32, keep_next: bool) -> Bloque {
        Bloque::ImagenAnclada {
            medio: 0,
            x_pt: x,
            y_pt: 73.7,
            ancho_pt: 100.0,
            alto_pt: 100.0,
            descripcion: None,
            detras: false,
            ancla_parrafo: false,
            keep_next,
        }
    }

    #[test]
    fn portador_suelto_no_se_fusiona() {
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![forma_anclada(10.0), parrafo_vacio(), forma_anclada(30.0)];
        let ctx = construir_ctx(&doc);
        let xml = xml_documento(&doc, &ctx);
        assert_eq!(xml.matches("<wp:anchor").count(), 2);
        assert_eq!(xml.matches("<w:p>").count(), 3);
    }

    #[test]
    fn racha_con_imagenes_ancladas_se_fusiona() {
        // (v0.40) Banda + 2 fotos ancladas seguidas (Cosmos p85)
        // van en un solo párrafo con 3 anclajes, y el keepNext de
        // una foto lo hereda el párrafo fusionado.
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![
            forma_anclada(0.0),
            imagen_anclada(0.0, true),
            imagen_anclada(397.5, false),
        ];
        let ctx = construir_ctx(&doc);
        let xml = xml_documento(&doc, &ctx);
        assert_eq!(xml.matches("<wp:anchor").count(), 3);
        assert_eq!(xml.matches("<w:p>").count(), 1);
        assert!(xml.contains("<w:keepNext/>"), "el párrafo fusionado hereda keepNext");
    }

    fn cuadro_anclado(y: f32) -> Bloque {
        Bloque::CuadroTexto {
            x_pt: 10.0,
            y_pt: y,
            ancho_pt: 80.0,
            alto_pt: 12.0,
            parrafos: vec![],
            borde: None,
            relleno: None,
            sobre_foto: true,
            rotacion_grados: 0.0,
            ancla_parrafo: true,
            anclado: true,
            espacio_antes_pt: 0.0,
            radio_pt: 0.0,
        }
    }

    #[test]
    fn r36_racha_de_cuadros_se_fusiona_con_dy_ajustado() {
        // (v0.63, R36) Tres cajas de texto ancladas seguidas (las
        // etiquetas de una figura, R23) van en un solo párrafo
        // portador; el dy relativo al párrafo de la segunda y la
        // tercera crece 1 pt por portador fusionado (10→11→12 pt),
        // para caer donde caían con su propio portador.
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![cuadro_anclado(10.0), cuadro_anclado(10.0), cuadro_anclado(10.0)];
        let ctx = construir_ctx(&doc);
        let xml = xml_documento(&doc, &ctx);
        assert_eq!(xml.matches("<wp:anchor").count(), 3);
        assert_eq!(xml.matches("<w:p>").count(), 1, "xml={}", xml);
        // posOffset verticales: 10, 11 y 12 pt en EMU (12700/pt).
        for pt in [10, 11, 12] {
            let emu = pt * 12700;
            assert!(
                xml.contains(&format!("<wp:posOffset>{}</wp:posOffset>", emu)),
                "falta dy de {} pt en {}",
                pt,
                xml
            );
        }
    }

    fn forma_anclada_detras(x: f32) -> Bloque {
        let mut f = forma_anclada(x);
        if let Bloque::Forma { detras, .. } = &mut f {
            *detras = true;
        }
        f
    }

    #[test]
    fn racha_se_corta_cuando_cambia_detras() {
        // (v0.43, punto 6c) Un portador detrás (behindDoc=1) entre
        // portadores delante (behindDoc=0) no se fusiona con ellos:
        // en LibreOffice, un behindDoc=1 al final de un párrafo que
        // antes trae behindDoc=0 hace que los de delante no se
        // dibujen (contraportada del Cosmos: escudo del Ministerio
        // y árbol CSIC perdidos por el rectángulo blanco de respaldo
        // del código de barras). Cada lado queda en su propio
        // párrafo portador; los anclajes son absolutos, así que la
        // posición no cambia.
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![
            forma_anclada(10.0),
            forma_anclada_detras(14.0),
            forma_anclada(20.0),
        ];
        let ctx = construir_ctx(&doc);
        let xml = xml_documento(&doc, &ctx);
        assert_eq!(xml.matches("<wp:anchor").count(), 3);
        assert_eq!(xml.matches("<w:p>").count(), 3, "xml={}", xml);
        // Ningún párrafo mezcla behindDoc=0 y behindDoc=1.
        for trozo in xml.split("<w:p>").skip(1) {
            let parrafo = trozo.split("</w:p>").next().unwrap_or("");
            let delante = parrafo.matches("behindDoc=\"0\"").count();
            let detras = parrafo.matches("behindDoc=\"1\"").count();
            assert!(
                delante == 0 || detras == 0,
                "párrafo con behindDoc mezclado: {}",
                parrafo
            );
        }
    }

    #[test]
    fn racha_homogenea_detras_sigue_fusionada() {
        // Dos portadores detrás seguidos sí se fusionan (el corte
        // es solo al cambiar de lado).
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![forma_anclada_detras(10.0), forma_anclada_detras(14.0)];
        let ctx = construir_ctx(&doc);
        let xml = xml_documento(&doc, &ctx);
        assert_eq!(xml.matches("<wp:anchor").count(), 2);
        assert_eq!(xml.matches("<w:p>").count(), 1, "xml={}", xml);
        assert_eq!(xml.matches("behindDoc=\"1\"").count(), 2);
    }

    #[test]
    fn capas_crecientes_en_orden_de_emision() {
        // (v0.76, R75) Cada objeto anclado lleva relativeHeight
        // creciente en orden de emisión (su id de dibujo): lo
        // emitido después pinta encima, como en el PDF. Antes
        // casi todo salía con 0 y el orden z era del lector.
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![forma_anclada_detras(10.0), forma_anclada(30.0)];
        let ctx = construir_ctx(&doc);
        let xml = xml_documento(&doc, &ctx);
        assert_eq!(xml.matches("relativeHeight=\"1\"").count(), 1, "xml={}", xml);
        assert_eq!(xml.matches("relativeHeight=\"2\"").count(), 1, "xml={}", xml);
        assert_eq!(xml.matches("relativeHeight=\"0\"").count(), 0, "xml={}", xml);
    }

    #[test]
    fn imagen_anclada_suelta_lleva_su_portador() {
        // Una foto anclada sin vecinos portadores sigue su brazo
        // propio: 1 párrafo, 1 anclaje, con su keepNext.
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![imagen_anclada(229.2, true)];
        let ctx = construir_ctx(&doc);
        let xml = xml_documento(&doc, &ctx);
        assert_eq!(xml.matches("<wp:anchor").count(), 1);
        assert_eq!(xml.matches("<w:p>").count(), 1);
        assert!(xml.contains("<w:keepNext/>"));
        // Posición medida: 229.2 pt = 2910840 EMU.
        assert!(xml.contains("<wp:positionH relativeFrom=\"page\"><wp:posOffset>2910840</wp:posOffset></wp:positionH>"));
    }

    fn parrafo_texto(texto: &str) -> Bloque {
        let mut p = parrafo_vacio();
        if let Bloque::Parrafo { corridas, .. } = &mut p {
            *corridas = vec![crate::lineas::Corrida {
                texto: texto.to_string(),
                negrita: false,
                cursiva: false,
                subrayado: false,
                tachado: false,
                vert_align: crate::lineas::VertAlign::Ninguno,
                resaltado: None,
                tamano: 11.0,
                fuente: "Liberation Serif".to_string(),
                color: None,
                enlace: None,
                enlace_interno: None,
                nota_pie: None,
                campo_formulario: None,
                lang: None,
            
                espaciado_letra_pt: 0.0,
            }];
        }
        p
    }

    #[test]
    fn cambio_seccion_se_adosa_al_parrafo_anterior() {
        // (v0.42, punto 2) Un CambioSeccion ya no emite un párrafo
        // vacío propio con el sectPr: el sectPr nextPage se adosa
        // al último párrafo real de la sección. El párrafo vacío
        // se derramaba a una página nueva cuando la página anterior
        // estaba llena y Word mostraba una página en blanco (Cosmos
        // p. 4 en el teléfono).
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![
            parrafo_texto("Portadilla"),
            Bloque::CambioSeccion {
                ancho_pt: 612.0,
                alto_pt: 792.0,
                margenes: None,
            },
            parrafo_texto("Texto del cuerpo"),
        ];
        let ctx = construir_ctx(&doc);
        let xml = xml_documento(&doc, &ctx);
        // Dos sectPr: el adosado (nextPage) y el final del cuerpo.
        assert_eq!(xml.matches("<w:sectPr>").count(), 2, "xml={}", xml);
        assert!(
            xml.contains("<w:type w:val=\"nextPage\"/>"),
            "el cambio de sección sigue siendo nextPage"
        );
        // Ningún párrafo con sectPr está vacío: el que lleva el
        // sectPr es un párrafo real con texto (antes era un párrafo
        // vacío propio, `<w:p><w:pPr><w:sectPr>...</w:pPr></w:p>`).
        for trozo in xml.split("<w:p>").skip(1) {
            let parrafo = trozo.split("</w:p>").next().unwrap_or("");
            if parrafo.contains("<w:sectPr>") {
                assert!(
                    parrafo.contains("<w:t"),
                    "el párrafo con sectPr debe llevar texto: {}",
                    parrafo
                );
            }
        }
        // Solo los 2 párrafos de texto (el sectPr final no es párrafo).
        assert_eq!(xml.matches("<w:p>").count(), 2, "xml={}", xml);
        // El sectPr va DENTRO del primer párrafo, antes de su cierre.
        let sect = xml.find("<w:sectPr>").unwrap();
        let cierre_primero = xml.find("</w:p>").unwrap();
        assert!(sect < cierre_primero, "xml={}", xml);
        // El texto de la portadilla sigue intacto.
        assert!(xml.contains("Portadilla"));
        assert!(xml.contains("Texto del cuerpo"));
    }

    #[test]
    fn cambio_seccion_sin_parrafo_anterior_emite_minimo() {
        // Sin párrafo anterior al que adosarse (cambio de sección
        // como primer bloque), el sectPr va en un párrafo mínimo
        // de 1 pt, no en un párrafo vacío de altura normal.
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![
            Bloque::CambioSeccion {
                ancho_pt: 612.0,
                alto_pt: 792.0,
                margenes: None,
            },
            parrafo_texto("Texto del cuerpo"),
        ];
        let ctx = construir_ctx(&doc);
        let xml = xml_documento(&doc, &ctx);
        assert_eq!(xml.matches("<w:sectPr>").count(), 2, "xml={}", xml);
        assert!(
            xml.contains("<w:spacing w:after=\"0\" w:before=\"0\" w:line=\"20\" w:lineRule=\"exact\"/><w:rPr><w:sz w:val=\"2\"/></w:rPr><w:sectPr>"),
            "el sectPr va en párrafo mínimo de 1 pt: xml={}",
            xml
        );
        assert_eq!(xml.matches("<w:p>").count(), 2, "xml={}", xml);
    }

    #[test]
    fn imagen_anclada_detras_va_behind_doc() {
        // (v0.42, punto 9) El fondo de una sola página va detrás
        // del texto; la foto normal, delante.
        let detras = xml_imagen_anclada("rId9", 10.0, 5.0, 280.0, 281.0, 1, None, true, false);
        assert!(
            detras.contains("behindDoc=\"1\""),
            "el fondo de página va detrás: {}",
            &detras[..detras.len().min(400)]
        );
        let delante = xml_imagen_anclada("rId9", 10.0, 5.0, 280.0, 281.0, 1, None, false, false);
        assert!(delante.contains("behindDoc=\"0\""), "la foto normal va delante");
    }

    #[test]
    fn imagen_anclada_a_parrafo_es_relativa_a_margen_y_parrafo() {
        // (v0.43, Trabajador B) Una foto de figura anclada a su
        // párrafo no usa coordenadas de página: H relativa al
        // margen, V relativa al párrafo portador.
        let xml = xml_imagen_anclada("rId9", -53.0, 0.0, 280.0, 281.0, 1, None, false, true);
        assert!(
            xml.contains("relativeFrom=\"margin\""),
            "H relativa al margen: {}",
            &xml[..xml.len().min(500)]
        );
        assert!(
            xml.contains("relativeFrom=\"paragraph\""),
            "V relativa al párrafo: {}",
            &xml[..xml.len().min(500)]
        );
        assert!(
            !xml.contains("relativeFrom=\"page\""),
            "nada de página: {}",
            &xml[..xml.len().min(500)]
        );
        // El desplazamiento negativo (fondo que empieza en el borde
        // de la página, a la izquierda del margen) se emite tal cual.
        assert!(xml.contains("<wp:posOffset>-673100</wp:posOffset>"));
    }

    #[test]
    fn dibujo_agrupado_anclado_a_parrafo_es_relativo() {
        // (v0.54, REGLA 2) Una imagen agrupada anclada a su párrafo
        // usa el mismo ancla relativa que una foto (margen/párrafo)
        // y va delante del texto; en diapositiva sigue siendo
        // absoluta de página.
        let xml =
            xml_dibujo_anclado_cuerpo("rId9", -23.0, 0.0, 119.0, 255.0, 1, true);
        assert!(
            xml.contains("relativeFrom=\"margin\""),
            "H relativa al margen: {}",
            &xml[..xml.len().min(500)]
        );
        assert!(
            xml.contains("relativeFrom=\"paragraph\""),
            "V relativa al párrafo: {}",
            &xml[..xml.len().min(500)]
        );
        assert!(
            !xml.contains("relativeFrom=\"page\""),
            "nada de página: {}",
            &xml[..xml.len().min(500)]
        );
        assert!(xml.contains("behindDoc=\"0\""), "el dibujo va delante");
        let pagina =
            xml_dibujo_anclado_cuerpo("rId9", 30.0, 352.0, 119.0, 255.0, 1, false);
        assert!(
            pagina.contains("relativeFrom=\"page\""),
            "diapositiva: absoluta de página: {}",
            &pagina[..pagina.len().min(500)]
        );
    }

    fn archivos_auditoria() -> Vec<(String, Vec<u8>)> {
        // Documento con 3 medios: image0 usado en el cuerpo,
        // image1 usado SOLO desde un encabezado (con sus propios
        // rId, que empiezan en 1 como los del documento) e image2
        // sin usar en ninguna parte.
        let documento = r#"<?xml version="1.0"?><w:document xmlns:w="urn:x" xmlns:r="urn:r"><w:body><w:p><w:r><w:drawing><a:blip r:embed="rId2" xmlns:a="urn:a"/></w:drawing></w:r></w:p></w:body></w:document>"#;
        let doc_rels = r#"<?xml version="1.0"?><Relationships xmlns="urn:r"><Relationship Id="rId1" Type="urn:styles" Target="styles.xml"/><Relationship Id="rId2" Type="urn:image" Target="media/image0.jpg"/><Relationship Id="rId3" Type="urn:image" Target="media/image1.jpg"/><Relationship Id="rId4" Type="urn:image" Target="media/image2.jpg"/></Relationships>"#;
        let header = r#"<?xml version="1.0"?><w:hdr xmlns:w="urn:x" xmlns:r="urn:r"><w:p><w:r><w:drawing><a:blip r:embed="rId1" xmlns:a="urn:a"/></w:drawing></w:r></w:p></w:hdr>"#;
        let header_rels = r#"<?xml version="1.0"?><Relationships xmlns="urn:r"><Relationship Id="rId1" Type="urn:image" Target="media/image1.jpg"/></Relationships>"#;
        vec![
            ("word/document.xml".to_string(), documento.as_bytes().to_vec()),
            (
                "word/_rels/document.xml.rels".to_string(),
                doc_rels.as_bytes().to_vec(),
            ),
            ("word/header1.xml".to_string(), header.as_bytes().to_vec()),
            (
                "word/_rels/header1.xml.rels".to_string(),
                header_rels.as_bytes().to_vec(),
            ),
            ("word/media/image0.jpg".to_string(), vec![1, 2, 3]),
            ("word/media/image1.jpg".to_string(), vec![4, 5, 6]),
            ("word/media/image2.jpg".to_string(), vec![7, 8, 9]),
        ]
    }

    #[test]
    fn auditoria_solo_marca_la_huerfana_real() {
        // (v0.42, punto 9) image0 se usa en el cuerpo e image1
        // SOLO desde el encabezado (rId1 del encabezado, distinto
        // del rId1 del documento): ninguna de las dos es huérfana.
        // Solo image2, sin dibujo en ninguna parte, se avisa.
        assert_eq!(
            auditar_medios(&archivos_auditoria()),
            vec!["image2.jpg".to_string()]
        );
    }

    #[test]
    fn auditoria_sin_huerfanas_es_vacia() {
        // Sin image2 en el paquete, la auditoría no avisa nada.
        let archivos: Vec<(String, Vec<u8>)> = archivos_auditoria()
            .into_iter()
            .filter(|(n, _)| n != "word/media/image2.jpg")
            .collect();
        assert!(auditar_medios(&archivos).is_empty());
    }

    fn parrafo_cargado() -> Bloque {
        // Un párrafo con TODOS los hijos de pPr que el escritor
        // puede emitir a la vez: pStyle, keepNext, pageBreakBefore
        // (por el SaltoPagina previo), framePr (capitular), numPr,
        // pBdr, shd, spacing, ind (izquierda Y derecha en un solo
        // elemento) y jc. En v0.41 este párrafo salía con 4 hijos
        // fuera de orden.
        Bloque::Parrafo {
            corridas: vec![Corrida {
                texto: "Texto".to_string(),
                negrita: false,
                cursiva: false,
                subrayado: false,
                tachado: false,
                vert_align: VertAlign::Ninguno,
                resaltado: None,
                tamano: 10.0,
                fuente: "Calibri".to_string(),
                color: None,
                enlace: None,
                enlace_interno: None,
                nota_pie: None,
                campo_formulario: None,
                lang: None,
            
                espaciado_letra_pt: 0.0,
            }],
            estilo: Estilo::Titulo1,
            lista: Some(crate::documento_logico::Lista {
                num_id: 1,
                nivel: 0,
                inicios: [None; 3],
                sangria_texto_pt: -1.0,
                colgante_pt: -1.0,
                vineta: None,
            }),
            espacio_antes_pt: 6.0,
            espacio_despues_pt: 6.0,
            centrado: true,
            justificado: false,
            colgante_pt: 0.0,
            sangria_derecha_pt: Some(36.0),
            alineacion_derecha: false,
            sombreado: Some("FF0000".to_string()),
            capitular: Some(3),
            sangria_izquierda_pt: Some(18.0),
            keep_next: true,
            titulo_por_rol: false,
            fin: (0.0, 0.0),
            paso_linea_pt: 12.0,
            borde_inferior: Some(((0, 0, 0), 0.75)),
            linea_exacta_panel: false,
        }
    }

    #[test]
    fn escritor_emite_ppr_en_orden_del_esquema() {
        // (v0.42, punto 10) Puerta de extremo a extremo: un .docx
        // escrito con todos los emisores de pPr (párrafo cargado,
        // imagen en línea, imagen anclada, fila de imágenes y racha
        // de portadores fusionados) pasa el validador sin ninguna
        // violación. Si un emisor futuro rompe el orden, este test
        // falla antes que la conversión escriba el archivo.
        use std::io::Read as _;
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![
            Bloque::SaltoPagina,
            parrafo_cargado(),
            Bloque::Imagen {
                medio: 0,
                ancho_pt: 100.0,
                alto_pt: 50.0,
                descripcion: None,
                alineacion: crate::modelo::Alineacion::Centro,
                espacio_antes_pt: 6.0,
                sombreado: Some("1948A0".to_string()),
                sangria_izquierda_pt: Some(18.0),
                sangria_derecha_pt: Some(18.0),
                keep_next: true,
            },
            imagen_anclada(0.0, true),
            Bloque::FilaImagenes {
                imagenes: vec![crate::documento_logico::ElementoFila::Imagen {
                    medio: 0,
                    ancho_pt: 50.0,
                    alto_pt: 50.0,
                    descripcion: None,
                    hueco_antes_pt: 0.0,
                }],
                alineacion: crate::modelo::Alineacion::Centro,
                espacio_antes_pt: 6.0,
            },
            forma_anclada(10.0),
            forma_anclada(14.0),
        ];
        let bytes = escribir_docx(&doc).expect("escribir_docx");
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
        let mut xml = String::new();
        zip.by_name("word/document.xml")
            .expect("document.xml")
            .read_to_string(&mut xml)
            .expect("leer document.xml");
        let violaciones = crate::orden_ppr::validar_orden_ppr(&xml);
        assert!(
            violaciones.is_empty(),
            "pPr fuera de orden:\n{}",
            violaciones.join("\n")
        );
        // El párrafo cargado lleva UN solo w:ind con ambas sangrías.
        assert_eq!(xml.matches("<w:ind ").count(), 2);
        assert!(xml.contains("<w:ind w:left=\"360\" w:right=\"720\"/>"));
    }

    fn parrafo_panel(texto: &str, estilo: Estilo, tamano: f32, paso: f32, marca: bool) -> Bloque {
        Bloque::Parrafo {
            corridas: vec![Corrida {
                texto: texto.to_string(),
                negrita: false,
                cursiva: false,
                subrayado: false,
                tachado: false,
                vert_align: VertAlign::Ninguno,
                resaltado: None,
                tamano,
                fuente: "Calibri".to_string(),
                color: None,
                enlace: None,
                enlace_interno: None,
                nota_pie: None,
                campo_formulario: None,
                lang: None,
            
                espaciado_letra_pt: 0.0,
            }],
            estilo,
            lista: None,
            espacio_antes_pt: 0.0,
            espacio_despues_pt: 0.0,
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
            paso_linea_pt: paso,
            borde_inferior: None,
            linea_exacta_panel: marca,
        }
    }

    #[test]
    fn panel_linea_exacta_exenta_de_guarda() {
        // (v0.49, W3) En un panel impuesto, el paso fijado por
        // recurrencia se escribe como línea exacta aunque sea menor
        // que 1,2× el tamaño (título 29 pt con paso 10 pt; Normal
        // 10 pt con paso 10 pt), con w:before="0" para anular el
        // antes del estilo del título. Sin la marca, la guarda v0.43
        // sigue bloqueando la línea exacta (line=240 auto).
        use std::io::Read as _;
        let mut doc = DocumentoSalida::default();
        doc.paso_cuerpo = 1.25;
        doc.bloques = vec![
            parrafo_panel("Un viaje al Cosmos", Estilo::Titulo1, 29.0, 10.0, true),
            parrafo_panel("Un viaje al Cosmos", Estilo::Titulo1, 29.0, 10.0, false),
            parrafo_panel("Texto normal", Estilo::Normal, 10.0, 10.0, true),
            parrafo_panel("Texto normal", Estilo::Normal, 10.0, 10.0, false),
        ];
        let bytes = escribir_docx(&doc).expect("escribir_docx");
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
        let mut xml = String::new();
        zip.by_name("word/document.xml")
            .expect("document.xml")
            .read_to_string(&mut xml)
            .expect("leer document.xml");
        assert!(
            xml.contains("<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"200\" w:lineRule=\"exact\"/>"),
            "título con marca lleva línea exacta: {}",
            xml
        );
        // (v0.77, R80) El título sin marca lleva before/after
        // explícitos (no hereda el antes del estilo) y sin línea.
        assert!(
            xml.contains("<w:spacing w:before=\"0\" w:after=\"0\"/>"),
            "título sin marca no lleva línea: {}",
            xml
        );
        assert_eq!(
            xml.matches("w:lineRule=\"exact\"").count(),
            2,
            "los dos con marca llevan línea exacta"
        );
        assert_eq!(
            xml.matches("w:lineRule=\"auto\"").count(),
            1,
            "solo el Normal sin marca lleva línea auto (el título sin marca no lleva línea)"
        );
    }

    #[test]
    fn forma_con_contenido_lleva_txbx_y_sin_contenido_no() {
        // (v0.60, R12) Con texto dentro, la forma lleva txBox="1"
        // y el wps:txbx con el contenido; sin texto, ni uno ni otro.
        let con = xml_forma_grafico(
            FormaNativa::Elipse,
            100.0,
            50.0,
            100.0,
            50.0,
            1.0,
            (0, 0, 0),
            Some((255, 242, 204)),
            true,
            &[],
            1,
            "<w:p><w:r><w:t>Texto dentro</w:t></w:r></w:p>",
            false, None,
        );
        assert!(con.contains("txBox=\"1\""), "con contenido lleva txBox: {}", con);
        assert!(con.contains("<wps:txbx>"), "con contenido lleva txbx: {}", con);
        assert!(con.contains("Texto dentro"), "el contenido va dentro: {}", con);
        // (v0.84, R115) Con holgura clara (50 pt de alto para una
        // línea) no lleva spAutoFit —encogía la forma— y el texto
        // se centra con anchor="ctr" conservando el tamaño.
        assert!(
            !con.contains("<a:spAutoFit/>") && con.contains("anchor=\"ctr\""),
            "con holgura centra sin spAutoFit: {}",
            con
        );
        let sin = xml_forma_grafico(
            FormaNativa::Elipse,
            100.0,
            50.0,
            100.0,
            50.0,
            1.0,
            (0, 0, 0),
            Some((255, 242, 204)),
            true,
            &[],
            1,
            "",
            false, None,
        );
        assert!(!sin.contains("txBox"), "sin contenido no lleva txBox: {}", sin);
        assert!(!sin.contains("<wps:txbx>"), "sin contenido no lleva txbx: {}", sin);
        assert!(
            !sin.contains("spAutoFit"),
            "sin contenido no lleva autofit: {}",
            sin
        );
    }
}
