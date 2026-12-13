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
    /// Caracteres del texto del PDF (líneas reconstruidas, ver
    /// lineas_texto_pagina) y espacios entre ellos. La densidad de
    /// espacios del PDF NO sirve de referencia sana: se calcula con la
    /// misma regla de huecos que pega las palabras, así que cuando el
    /// extractor las pega, el PDF también sale pegado (D3, v0.52).
    pub caracteres_pdf: usize,
    /// Espacios del texto del PDF (líneas reconstruidas).
    pub espacios_pdf: usize,
    /// Caracteres del texto del Word escrito (w:t).
    pub caracteres_docx: usize,
    /// Espacios del texto del Word escrito (w:t).
    pub espacios_docx: usize,
    /// Letras (is_alphabetic) del texto del Word escrito.
    pub letras_docx: usize,
    /// Letras CJK (ideogramas, hiragana, katakana, hangul) del texto
    /// del Word: en esos sistemas las palabras no se separan con
    /// espacios, así que una densidad baja es normal y no es pegado.
    pub letras_cjk_docx: usize,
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

/// ¿Es un carácter CJK (ideogramas, hiragana, katakana, hangul)?
/// En esos sistemas de escritura las palabras no se separan con
/// espacios: una densidad de espacios baja es normal, no pegado (D3).
fn es_cjk(c: char) -> bool {
    matches!(c,
        '\u{3400}'..='\u{4DBF}'
        | '\u{4E00}'..='\u{9FFF}'
        | '\u{3040}'..='\u{309F}'
        | '\u{30A0}'..='\u{30FF}'
        | '\u{AC00}'..='\u{D7AF}')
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
/// Además de palabras y tablas, acumula caracteres, espacios,
/// letras y letras CJK del texto (w:t) — la densidad de espacios del
/// Word es la que delata el pegado de palabras (D3, v0.52): contar
/// solo palabras no lo ve. Se cuenta sobre el párrafo unido, como las
/// palabras: los saltos de párrafo no son caracteres ni espacios.
fn contar_xml(
    xml: &str,
    palabras: &mut usize,
    tablas: &mut usize,
    caracteres: &mut usize,
    espacios: &mut usize,
    letras: &mut usize,
    letras_cjk: &mut usize,
) {
    let mut lector = Reader::from_str(xml);
    lector.config_mut().trim_text(false);
    let mut en_t = false;
    let mut parrafo = String::new();
    let contar_parrafo = |parrafo: &mut String,
                          palabras: &mut usize,
                          caracteres: &mut usize,
                          espacios: &mut usize,
                          letras: &mut usize,
                          letras_cjk: &mut usize| {
        *palabras += parrafo.split_whitespace().count();
        *caracteres += parrafo.chars().count();
        for c in parrafo.chars() {
            if c == ' ' {
                *espacios += 1;
            }
            if c.is_alphabetic() {
                *letras += 1;
                if es_cjk(c) {
                    *letras_cjk += 1;
                }
            }
        }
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
                    contar_parrafo(&mut parrafo, palabras, caracteres, espacios, letras, letras_cjk);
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
                    contar_parrafo(&mut parrafo, palabras, caracteres, espacios, letras, letras_cjk);
                }
            }
            Ok(Event::Eof) => break,
            _ => {}
        }
    }
    contar_parrafo(&mut parrafo, palabras, caracteres, espacios, letras, letras_cjk);
}

/// Textos de las líneas de una página del PDF, unidos como los cuenta
/// el Word (misma regla que la reconstrucción: hueco entre fragmentos >
/// 0.1× el tamaño de fuente = espacio; si no, se pegan — "09:45" + "–"
/// + "10:45" = 1 palabra, no 3; lo mismo "resource" + "-" +
/// "constrained"). Los pies de página (y > alto - 55) se saltan, como
/// hace agrupar_lineas: el Word los quita (el "Página N" es un campo,
/// no texto). La comparten la verificación global (palabras_pdf) y la
/// visual por página (verificacion_visual, v0.35).
///
/// (v0.67, R47) Qué pasa: un encabezado con tracking (Skia/Chromium
/// dibuja glifo a glifo con ~1,48 pt extra entre letras y los
/// espacios como glifos) salía contado letra a letra: el verificador
/// filtraba los fragmentos de solo espacio antes de agrupar y unía
/// con el hueco crudo, que supera 0.1× el tamaño, así que cada letra
/// era una «palabra» (462 frente a 422 reales en el control de
/// diagramas: 40 letras contadas de más, artefacto de conteo, no
/// palabras perdidas). Por qué: la reconstrucción ya restaba el
/// tracking desde v0.52 (`seguimiento_linea`, W1), pero el
/// verificador no. Ahora los glifos de espacio se conservan al
/// agrupar (como en `agrupar_lineas`) y cada línea une con
/// hueco > seguimiento + espacio_factor × tamaño, igual que
/// `Linea::corridas`/`texto_linea`.
pub(crate) fn lineas_texto_pagina(p: &PaginaExtraida, config: &Config) -> Vec<String> {
    // (v0.67, R47) Solo se quitan los fragmentos sin texto: el de
    // solo espacios es el espacio de palabra y delata el tracking.
    let mut frags: Vec<&Fragmento> = p
            .fragmentos
            .iter()
            .filter(|f| !f.texto.is_empty())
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
                // (v0.67, R47) Tracking de la columna fuera del hueco.
                let seguimiento = crate::lineas::seguimiento_linea_refs(columna);
                let mut texto = String::new();
                for (k, f) in columna.iter().enumerate() {
                    if k > 0 {
                        let prev = columna[k - 1];
                        if crate::lineas::hueco_entre(prev, f)
                            > seguimiento + config.espacio_factor * f.tamano
                            && !texto.ends_with(char::is_whitespace)
                        {
                            texto.push(' ');
                        }
                    }
                    // Dos espacios de glifo seguidos son uno solo
                    // (mismo criterio que texto_linea, v0.52).
                    if f.texto.trim().is_empty() && texto.ends_with(char::is_whitespace) {
                        continue;
                    }
                    texto.push_str(&crate::docx_salida::sanear_texto(&f.texto, &f.fuente));
                }
                if !texto.trim().is_empty() {
                    textos_lineas.push(texto);
                }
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
                // (v0.67, R47) Tracking de la línea fuera del hueco;
                // el hueco se mide con hueco_entre, como en
                // corridas/texto_linea (también vale si la línea se
                // lee al revés, RTL).
                let seguimiento = crate::lineas::seguimiento_linea_refs(linea);
                let mut texto = String::new();
                for (k, f) in linea.iter().enumerate() {
                    if k > 0 {
                        let prev = linea[k - 1];
                        if crate::lineas::hueco_entre(prev, f)
                            > seguimiento + config.espacio_factor * f.tamano
                            && !texto.ends_with(char::is_whitespace)
                        {
                            texto.push(' ');
                        }
                    }
                    // Dos espacios de glifo seguidos son uno solo
                    // (mismo criterio que texto_linea, v0.52).
                    if f.texto.trim().is_empty() && texto.ends_with(char::is_whitespace) {
                        continue;
                    }
                    texto.push_str(&crate::docx_salida::sanear_texto(&f.texto, &f.fuente));
                }
                if !texto.trim().is_empty() {
                    textos_lineas.push(texto);
                }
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
/// verificación avisaba en falso. Devuelve también caracteres y
/// espacios del mismo texto, para la densidad de espacios (D3).
fn palabras_pdf(pdf: &PdfLeido, config: &Config) -> (usize, usize, usize) {
    let mut palabras: Vec<String> = Vec::new();
    let mut caracteres = 0usize;
    let mut espacios = 0usize;
    for p in &pdf.paginas {
        for texto in lineas_texto_pagina(p, config) {
            caracteres += texto.chars().count();
            espacios += texto.chars().filter(|&c| c == ' ').count();
            palabras.extend(texto.split_whitespace().map(|w| w.to_string()));
        }
    }
    (palabras.len(), caracteres, espacios)
}

/// Densidad de espacios: espacios por cada 100 caracteres. Texto
/// latino sano: 7-17 (padrón 7,1; Cosmos 13,7; evolución 12,5;
/// medido con pdftotext en los 4 controles, v0.52). Un Word con las
/// palabras pegadas cae a ~1,5.
pub fn densidad_espacios_100(caracteres: usize, espacios: usize) -> f32 {
    if caracteres == 0 {
        return 0.0;
    }
    espacios as f32 * 100.0 / caracteres as f32
}

/// ¿El Word trae las palabras pegadas? (D3, v0.52)
/// Regla general: si el texto del Word tiene una densidad de espacios
/// patológicamente baja para texto latino, las palabras están pegadas.
/// El conteo por palabras no ve este defecto: las palabras pegadas
/// cuentan como una sola en ambos lados (PDF 1381 frente a Word 1420
/// con 6183 palabras reales en el PDF nuevo), y la densidad del PDF
/// tampoco sirve de referencia: se calcula con la misma regla de
/// huecos que las pega, así que el PDF también sale pegado (1,6/100
/// en ambos lados). Por eso la referencia es la densidad normal del
/// texto latino, no el PDF. No dispara si el texto es corto (la
/// densidad no es significativa), si es mayoritariamente CJK (sin
/// espacios entre palabras por sistema) o si casi no tiene letras
/// (tablas numéricas, códigos: no hay palabras que pegar).
pub fn pegado_palabras(v: &Verificacion) -> bool {
    // Texto suficiente para que la densidad sea significativa.
    if v.caracteres_docx < 2000 {
        return false;
    }
    // Mayoría CJK: la densidad baja es normal en ese sistema.
    if v.letras_cjk_docx * 5 >= v.caracteres_docx {
        return false;
    }
    // Casi sin letras: no hay palabras que pegar.
    let sin_espacios = v.caracteres_docx.saturating_sub(v.espacios_docx);
    if sin_espacios == 0 || v.letras_docx * 5 < sin_espacios * 2 {
        return false;
    }
    // Densidad patológicamente baja para texto latino (< 5/100; el
    // control más denso en tablas, el padrón, trae 7,1/100, y un Word
    // con las palabras pegadas trae ~1,6/100).
    v.espacios_docx * 100 < 5 * v.caracteres_docx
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
    let (palabras, caracteres, espacios) = palabras_pdf(pdf, config);
    v.palabras_pdf = palabras;
    v.caracteres_pdf = caracteres;
    v.espacios_pdf = espacios;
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
                    contar_xml(
                        &texto,
                        &mut v.palabras_docx,
                        &mut v.tablas_docx,
                        &mut v.caracteres_docx,
                        &mut v.espacios_docx,
                        &mut v.letras_docx,
                        &mut v.letras_cjk_docx,
                    );
                }
            }
        }
    }
    v
}

#[cfg(test)]
mod pruebas_pegado_palabras {
    use super::*;

    fn verificacion(
        caracteres_docx: usize,
        espacios_docx: usize,
        letras_docx: usize,
        letras_cjk_docx: usize,
    ) -> Verificacion {
        Verificacion {
            caracteres_docx,
            espacios_docx,
            letras_docx,
            letras_cjk_docx,
            ..Verificacion::default()
        }
    }

    #[test]
    fn densidad_espacios_100_mide_bien() {
        // El Word del PDF nuevo (v0.51): 512 espacios en 31.856 caracteres.
        assert!((densidad_espacios_100(31856, 512) - 1.61).abs() < 0.01);
        assert!((densidad_espacios_100(347803, 47683) - 13.71).abs() < 0.01);
        assert_eq!(densidad_espacios_100(0, 0), 0.0);
    }

    #[test]
    fn pegado_dispara_con_densidad_colapsada() {
        // Como el PDF nuevo: mucho texto latino, casi sin espacios.
        let v = verificacion(31856, 512, 30000, 0);
        assert!(pegado_palabras(&v));
    }

    #[test]
    fn pegado_no_dispara_texto_sano() {
        // Como el Cosmos: 13,7 espacios por cada 100 caracteres.
        let v = verificacion(300000, 41100, 240000, 0);
        assert!(!pegado_palabras(&v));
    }

    #[test]
    fn pegado_no_dispara_tabla_densa_sana() {
        // Como el padrón: 7,1 espacios por cada 100 caracteres, el
        // control sano con la densidad más baja. Margen hasta el
        // umbral (5/100) sin falsas alarmas.
        let v = verificacion(900000, 63900, 600000, 0);
        assert!(!pegado_palabras(&v));
    }

    #[test]
    fn pegado_no_dispara_texto_corto() {
        // Pocas palabras: la densidad no es significativa.
        let v = verificacion(500, 5, 450, 0);
        assert!(!pegado_palabras(&v));
    }

    #[test]
    fn pegado_no_dispara_texto_cjk() {
        // Texto chino/japonés: sin espacios entre palabras por sistema.
        let v = verificacion(20000, 100, 18000, 18000);
        assert!(!pegado_palabras(&v));
    }

    #[test]
    fn pegado_no_dispara_tabla_numerica() {
        // Casi sin letras: no hay palabras que pegar.
        let v = verificacion(5000, 100, 200, 0);
        assert!(!pegado_palabras(&v));
    }

    #[test]
    fn contar_xml_cuenta_caracteres_espacios_y_letras() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hola mundo</w:t></w:r><w:r><w:t>otra</w:t></w:r></w:p><w:p><w:r><w:t>你好</w:t></w:r></w:p></w:body></w:document>"#;
        let (mut palabras, mut tablas) = (0, 0);
        let (mut caracteres, mut espacios, mut letras, mut cjk) = (0, 0, 0, 0);
        contar_xml(
            xml,
            &mut palabras,
            &mut tablas,
            &mut caracteres,
            &mut espacios,
            &mut letras,
            &mut cjk,
        );
        // "Hola mundootra" (las corridas se unen) + "你好": 3 palabras,
        // 16 caracteres, 1 espacio, 15 letras (13 latinas + 2 CJK).
        assert_eq!(palabras, 3);
        assert_eq!(caracteres, 16);
        assert_eq!(espacios, 1);
        assert_eq!(letras, 15);
        assert_eq!(cjk, 2);
    }
}

#[cfg(test)]
mod pruebas_tracking_r47 {
    use super::*;

    fn fragmento(texto: &str, x: f32, y: f32, tamano: f32, ancho: f32) -> Fragmento {
        Fragmento {
            texto: texto.to_string(),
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
            orden: 0,
            desplazamiento: 0.0,
            resaltado: None,
            mcid: None,
            orden_estructura: None,
            rol_estructura: None,
            lang: None,
            campo_formulario: None,
            de_ocr: false,
        }
    }

    fn pagina(fragmentos: Vec<Fragmento>) -> PaginaExtraida {
        PaginaExtraida {
            numero: 1,
            ancho_pt: 612.0,
            alto_pt: 792.0,
            rotacion: 0,
            cropbox: None,
            cropbox_descartado: None,
            cropbox_descartado_por_figura: false,
            fragmentos,
            tiene_imagen: false,
            imagenes: vec![],
            imagenes_fallidas: vec![],
            texto_rotado: false,
            contenido_truncado: false,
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

    #[test]
    fn r47_encabezado_con_tracking_cuenta_palabras_no_letras() {
        // (v0.67, R47) Encabezado glifo a glifo con tracking de
        // 1,48 pt (Skia/Chromium) y los espacios como glifos:
        // «1 · A B R A H Á N» son 3 palabras, no 9. Antes el
        // verificador filtraba los glifos de espacio y el hueco de
        // tracking (1,48 > 0,1 × 9 pt) partía cada letra.
        let glifos = ["1", " ", "·", " ", "A", "B", "R", "A", "H", "Á", "N"];
        let mut x = 60.0f32;
        let mut fragmentos = Vec::new();
        for g in glifos {
            let ancho = if g == " " || g == "·" { 2.5 } else { 5.0 };
            fragmentos.push(fragmento(g, x, 100.0, 9.0, ancho));
            x += ancho + 1.48;
        }
        let p = pagina(fragmentos);
        let lineas = lineas_texto_pagina(&p, &Config::default());
        assert_eq!(lineas, vec!["1 · ABRAHÁN".to_string()]);
        assert_eq!(palabras_pagina(&p, &Config::default()), 3);
    }

    #[test]
    fn r47_sin_glifo_de_espacio_el_hueco_sigue_siendo_espacio() {
        // (v0.67, R47) Sin glifo de espacio no hay tracking que
        // restar (seguimiento = 0): el hueco entre palabras sigue
        // partiendo, como siempre.
        let p = pagina(vec![
            fragmento("Hola", 60.0, 100.0, 12.0, 30.0),
            fragmento("mundo", 95.0, 100.0, 12.0, 35.0),
        ]);
        let lineas = lineas_texto_pagina(&p, &Config::default());
        assert_eq!(lineas, vec!["Hola mundo".to_string()]);
        assert_eq!(palabras_pagina(&p, &Config::default()), 2);
    }
}
