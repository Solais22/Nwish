//! Pdf entrada imagenes (v0.41, punto 5).
//!
//! Código movido sin cambios desde src/pdf_entrada.rs; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use crate::pdf_entrada::{FormatoImagen, ImagenExtraida};
use crate::pdf_entrada_filtros::{codificar_png, codificar_png_rgba, componer_smask_sobre_blanco, decodificar_ccitt, decodificar_jbig2, decodificar_jpx, deshacer_predictores, desempaquetar, filtros_de, muestras_a_rgb, parametros_de_filtro, parametros_flate, pelar_filtros};
use crate::registro_logs::{CodigoError, log_aviso};
use lopdf::{Dictionary, Document};
use std::io::Cursor;
use crate::pdf_entrada_color::{EspacioColorResuelto, cmyk_a_rgb_u8, numeros_array, resolver_espacio_color};
use crate::pdf_reparacion::dict_get;

pub(crate) fn decodificar_imagen(
    doc: &Document,
    id: lopdf::ObjectId,
    nombre: &str,
    color_mascara: Option<(u8, u8, u8)>,
) -> Result<(Vec<u8>, FormatoImagen, Option<String>), String> {
    let stream = doc
        .get_object(id)
        .map_err(|e| e.to_string())?
        .as_stream()
        .map_err(|e| e.to_string())?;
    decodificar_imagen_datos(doc, &stream.dict, &stream.content, nombre, color_mascara)
}

/// Decodifica una ImageMask (plantilla de 1 bit, v0.43, punto 6) a
/// RGBA: cada muestra pintada sale con el color no-trazado vigente y
/// alfa 255, y cada muestra que no pinta sale transparente (alfa 0,
/// v0.43 punto 6b — la plantilla no es un rectángulo blanco: el
/// fondo del PDF se ve a través). /Decode [0 1] (por defecto): la
/// muestra 0 pinta, la 1 no; [1 0] invierte. Solo BPC=1. CCITT y
/// JBIG2 se decodifican con su propio decodificador (dan grises
/// 0/255: 0 es la marca = muestra 0); Flate/LZW/RunLength/sin
/// filtro se pelan y desempaquetan a bits.
/// Si el color es None (no se conoce), se pinta en negro con aviso.
fn decodificar_mascara(
    doc: &Document,
    dict: &Dictionary,
    contenido: &[u8],
    ancho: u32,
    alto: u32,
    color_mascara: Option<(u8, u8, u8)>,
) -> Result<(Vec<u8>, Option<String>), String> {
    let bpc = dict_get(dict, b"BitsPerComponent")
        .and_then(|v| v.as_float().ok())
        .unwrap_or(1.0) as u32;
    if bpc != 1 {
        return Err(format!(
            "máscara de imagen (ImageMask) con BitsPerComponent {} no soportada",
            bpc
        ));
    }
    let decode = dict_get(dict, b"Decode")
        .map(numeros_array)
        .unwrap_or_default();
    let invertida = decode.len() >= 2 && decode[0] > decode[1];
    let (color, aviso_color) = match color_mascara {
        Some(c) => (c, None),
        None => (
            (0, 0, 0),
            Some(
                "plantilla ImageMask con color vigente desconocido; se pintó en negro"
                    .to_string(),
            ),
        ),
    };
    // Muestras 0/1, en orden de fila: 0 = marca (negro CCITT).
    let muestras: Vec<u8> = {
        let filtros = filtros_de(dict);
        let terminal = filtros.iter().rposition(|f| {
            matches!(
                f.as_str(),
                "JPXDecode" | "CCITTFaxDecode" | "CCF" | "JBIG2Decode" | "DCTDecode" | "DCT"
            )
        });
        match terminal {
            Some(pos) if matches!(filtros[pos].as_str(), "CCITTFaxDecode" | "CCF") => {
                let datos = if pos == 0 {
                    contenido.to_vec()
                } else {
                    pelar_filtros(contenido, &filtros[..pos], dict).map_err(|e| {
                        format!("no se pudieron pelar los filtros previos: {}", e)
                    })?
                };
                let (rgb, _, _) = decodificar_ccitt(&datos, dict, ancho, alto, pos)?;
                rgb.chunks(3)
                    .map(|px| if px[0] == 0 { 0u8 } else { 1u8 })
                    .collect()
            }
            Some(pos) if filtros[pos].as_str() == "JBIG2Decode" => {
                let datos = if pos == 0 {
                    contenido.to_vec()
                } else {
                    pelar_filtros(contenido, &filtros[..pos], dict).map_err(|e| {
                        format!("no se pudieron pelar los filtros previos: {}", e)
                    })?
                };
                let (rgb, _, _) = decodificar_jbig2(doc, &datos, dict, ancho, alto, pos)?;
                rgb.chunks(3)
                    .map(|px| if px[0] == 0 { 0u8 } else { 1u8 })
                    .collect()
            }
            Some(_) => {
                return Err(
                    "máscara de imagen (ImageMask) con filtro de formato (JPEG/JPX) no soportada"
                        .to_string(),
                );
            }
            None => {
                let peladas = pelar_filtros(contenido, &filtros, dict)
                    .map_err(|e| format!("no se pudo decodificar: {}", e))?;
                let indice = filtros
                    .iter()
                    .rposition(|f| {
                        matches!(
                            f.as_str(),
                            "FlateDecode" | "Fl" | "LZWDecode" | "LZW" | "BrotliDecode"
                        )
                    })
                    .unwrap_or(0);
                let (predictor, _, columnas_parm, _) = parametros_flate(dict, indice);
                let columnas = columnas_parm.unwrap_or(ancho);
                let sin_predictor =
                    deshacer_predictores(&peladas, columnas, alto, 1, 1, predictor)?;
                let total = ancho as usize * alto as usize;
                let (bits, _) = desempaquetar(&sin_predictor, 1, total);
                bits
            }
        }
    };
    let total = ancho as usize * alto as usize;
    if muestras.len() < total {
        return Err(format!(
            "máscara de imagen (ImageMask) incompleta: {} muestras de {}",
            muestras.len(),
            total
        ));
    }
    // RGBA (v0.43, punto 6b): una ImageMask es una plantilla — la
    // muestra que no pinta es TRANSPARENTE (el fondo del PDF se ve
    // a través), no blanca. Con fondo blanco opaco, los logos de la
    // contraportada del Cosmos (escudo del Ministerio, árbol CSIC)
    // salían en una caja blanca sobre el fondo gris. El píxel
    // transparente lleva blanco con alfa 0: si un visor ignorara el
    // alfa, caería en el blanco de antes, no en negro.
    let mut rgba = Vec::with_capacity(total * 4);
    for m in muestras.iter().take(total) {
        // Muestra 0 pinta (salvo Decode invertido); muestra 1 no.
        let pinta = if invertida { *m == 1 } else { *m == 0 };
        if pinta {
            rgba.push(color.0);
            rgba.push(color.1);
            rgba.push(color.2);
            rgba.push(255);
        } else {
            rgba.push(255);
            rgba.push(255);
            rgba.push(255);
            rgba.push(0);
        }
    }
    Ok((rgba, aviso_color))
}

/// Decodifica los datos de una imagen (XObject o inline, v0.18) a
/// bytes listos para el .docx (JPEG tal cual o PNG codificado).
/// (v0.37) Marca APP14 de un JPEG: el byte de transformada de color
/// de Adobe. 2 = YCCK (los 4 componentes son Y, Cb, Cr, K),
/// 0 = CMYK plano, 1 = YCbCr. None = sin marca APP14.
pub(crate) fn transform_app14(datos: &[u8]) -> Option<u8> {
    if datos.len() < 4 || datos[0] != 0xFF || datos[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 4 <= datos.len() {
        if datos[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = datos[i + 1];
        if m == 0xD8 || m == 0xD9 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([datos[i + 2], datos[i + 3]]) as usize;
        if len < 2 || i + 2 + len > datos.len() {
            return None;
        }
        if m == 0xEE && len >= 14 && &datos[i + 4..i + 9] == b"Adobe" {
            return Some(datos[i + 4 + 11]);
        }
        if m == 0xDA {
            return None; // Empieza el scan: no quedan más cabeceras.
        }
        i += 2 + len;
    }
    None
}

/// (v0.37) Quita el segmento APP14 de un JPEG. Sin esa marca el
/// decodificador devuelve las muestras crudas tal cual las escribió
/// el productor, sin aplicar la conversión YCCK→CMYK que es la que
/// invierte los colores en Word/WPS/LibreOffice.
pub(crate) fn quitar_segmento_app14(datos: &[u8]) -> Vec<u8> {
    let mut i = 2usize;
    while i + 4 <= datos.len() {
        if datos[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = datos[i + 1];
        if m == 0xD8 || m == 0xD9 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([datos[i + 2], datos[i + 3]]) as usize;
        if len < 2 || i + 2 + len > datos.len() {
            break;
        }
        if m == 0xEE && len >= 14 && &datos[i + 4..i + 9] == b"Adobe" {
            let mut salida = Vec::with_capacity(datos.len() - 2 - len);
            salida.extend_from_slice(&datos[..i]);
            salida.extend_from_slice(&datos[i + 2 + len..]);
            return salida;
        }
        if m == 0xDA {
            break;
        }
        i += 2 + len;
    }
    datos.to_vec()
}

/// (v0.38) Conversión YCCK→RGB con nuestra propia matemática G1 (no se
/// delega en ninguna librería de color: el otro motor llama a
/// MuPDF/Pixmap para esto; nosotros calculamos las muestras).
///
/// La fórmula F3 de v0.37 leía (Y, Cb, Cr, K) = (c3, c2, c1, c0) con
/// el croma en su signo normal: acertaba el brillo y el gráfico
/// Fig 1.3, pero giraba el tono en las fotos (la portada salía con
/// estrellas rosas y cielo verde azulado; el tránsito de Venus rosa
/// en vez de amarillo-verdoso; image283 violeta en vez de verde).
/// Medido en v0.38 contra renders de MuPDF/Poppler: la F3 gana solo
/// en 49 de las 269 imágenes YCCK del libro, y por poco (margen total
/// 158); la G1 gana en 220, con error medio total 27,4 frente a 37,7.
///
/// La G1 lee (Y, Cb, Cr, K) = (c3, c1, c2, c0) — Cb y Cr
/// intercambiados respecto a F3 — y con el croma NEGADO
/// (usa 128−x en vez de x−128): el productor guarda los canales de
/// croma invertidos (255 − croma), así que el delta correcto es el
/// negado. K sigue como atenuador (255−K)/255. Comprobado de primera
/// mano: portada (estrellas amarillas, cielo azul), Venus (sol
/// amarillo), image283 (verde), Fig 1.3 (azul claro) y Fig 1.2
/// (oscura) salen como en el render de Poppler/MuPDF. La fórmula con
/// los canales en orden de archivo (Y,Cb,Cr,K)=(c0,c1,c2,c3) se probó
/// y da casi negro — no es la correcta para estos archivos.
pub(crate) fn convertir_ycck_a_rgb(muestras: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(muestras.len() / 4 * 3);
    let q = |v: f32| v.clamp(0.0, 255.0).round() as u8;
    for px in muestras.chunks_exact(4) {
        let (c0, c1, c2, c3) = (px[0] as f32, px[1] as f32, px[2] as f32, px[3] as f32);
        let f = (255.0 - c0) / 255.0;
        let r = (c3 - 1.402 * (c2 - 128.0)) * f;
        let g = (c3 + 0.34414 * (c1 - 128.0) + 0.71414 * (c2 - 128.0)) * f;
        let b = (c3 - 1.772 * (c1 - 128.0)) * f;
        rgb.push(q(r));
        rgb.push(q(g));
        rgb.push(q(b));
    }
    rgb
}

/// (v0.37) Conversión CMYK plano→RGB con la calibración v0.35
/// (`cmyk_a_rgb_u8`), para los JPEG CMYK de verdad (marca APP14 0
/// o ausente, ColorTransform 0): sus muestras sí son (C, M, Y, K).
pub(crate) fn convertir_cmyk_plano_a_rgb(muestras: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(muestras.len() / 4 * 3);
    for px in muestras.chunks_exact(4) {
        let (r, g, b) = cmyk_a_rgb_u8(
            px[0] as f32 / 255.0,
            px[1] as f32 / 255.0,
            px[2] as f32 / 255.0,
            px[3] as f32 / 255.0,
        );
        rgb.push(r);
        rgb.push(g);
        rgb.push(b);
    }
    rgb
}

/// (v0.37) Convierte un JPEG de 4 componentes a RGB de 8 bits.
/// Devuelve None si no hay nada que convertir (no es 4 componentes,
/// ni el PDF lo declara CMYK ni trae marca APP14) o si algo falla.
/// (v0.45) Extraído de `convertir_jpeg_cmyk_a_rgb`: el camino con
/// SMask necesita estos mismos bytes RGB para componer la máscara
/// antes de re-codificar; re-codificar a JPEG y volver a decodificar
/// añadiría otra pasada con pérdida.
pub(crate) fn jpeg_4comp_a_rgb(
    doc: &Document,
    dict: &Dictionary,
    datos: &[u8],
    indice_filtro: usize,
) -> Option<(Vec<u8>, u32, u32)> {
    let transform = transform_app14(datos);
    // ¿El PDF declara CMYK? (DeviceCMYK, o ICCBased con alternativa CMYK).
    let espacio_pdf_cmyk = dict_get(dict, b"ColorSpace")
        .map(|o| matches!(resolver_espacio_color(doc, o), EspacioColorResuelto::Cmyk))
        .unwrap_or(false);
    // ColorTransform del DecodeParms (1 = YCCK según el PDF).
    let parms = parametros_de_filtro(dict, indice_filtro);
    let color_transform = parms
        .as_ref()
        .and_then(|p| dict_get(p, b"ColorTransform"))
        .and_then(|v| v.as_float().ok())
        .map(|v| v as i32);
    // Solo tocamos JPEGs de 4 componentes que el PDF o la marca
    // señalan como CMYK/YCCK. Un JPEG RGB de 3 componentes se copia
    // tal cual (ya se ve bien en Word).
    if !espacio_pdf_cmyk && transform.is_none() && color_transform.is_none() {
        return None;
    }
    // Decodificar las muestras crudas (sin APP14, para que el
    // decodificador no aplique su conversión YCCK→CMYK).
    let sin_app14 = quitar_segmento_app14(datos);
    let mut dec = jpeg_decoder::Decoder::new(Cursor::new(&sin_app14));
    dec.read_info().ok()?;
    let info = dec.info()?;
    if !matches!(info.pixel_format, jpeg_decoder::PixelFormat::CMYK32) {
        return None;
    }
    let ancho = info.width as usize;
    let alto = info.height as usize;
    if ancho == 0 || alto == 0 {
        return None;
    }
    let muestras = dec.decode().ok()?;
    if muestras.len() != ancho * alto * 4 {
        return None;
    }
    // YCCK si la marca APP14 dice 2 o el PDF dice ColorTransform=1;
    // CMYK plano en caso contrario (marca 0 o ausente).
    let es_ycck = transform == Some(2) || color_transform == Some(1);
    let rgb = if es_ycck {
        convertir_ycck_a_rgb(&muestras)
    } else {
        convertir_cmyk_plano_a_rgb(&muestras)
    };
    if rgb.len() != ancho * alto * 3 {
        return None;
    }
    Some((rgb, ancho as u32, alto as u32))
}

/// (v0.37) Convierte un JPEG de 4 componentes a JPEG RGB.
/// Devuelve None si no hay nada que convertir (no es 4 componentes,
/// ni el PDF lo declara CMYK ni trae marca APP14) o si algo falla;
/// en ese caso el llamador copia los bytes tal cual (comportamiento
/// anterior) y la conversión no se tumba por una imagen. Nunca
/// devuelve un error: una imagen no puede tumbar el documento.
pub(crate) fn convertir_jpeg_cmyk_a_rgb(
    doc: &Document,
    dict: &Dictionary,
    datos: &[u8],
    indice_filtro: usize,
) -> Option<Vec<u8>> {
    let (rgb, ancho, alto) = jpeg_4comp_a_rgb(doc, dict, datos, indice_filtro)?;
    // Re-codificar como JPEG RGB (calidad 90): es lo que Word, WPS y
    // LibreOffice leen bien; un JPEG CMYK lo muestran en negativo.
    let mut buf = Vec::new();
    let mut cod = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90);
    cod.encode(&rgb, ancho, alto, image::ColorType::Rgb8)
        .ok()?;
    Some(buf)
}

/// Si la imagen trae SMask, la compone sobre el RGB decodificado y
/// devuelve None (ya no hay aviso que dar); si no trae o no se pudo
/// componer, devuelve el aviso original.
fn aviso_smask_compuesta(
    doc: &Document,
    dict: &Dictionary,
    rgb: &mut [u8],
    ancho: u32,
    alto: u32,
    aviso: Option<String>,
) -> Option<String> {
    if dict.get(b"SMask").is_err() {
        return aviso;
    }
    let (aplicada, _) = componer_smask_sobre_blanco(doc, dict, rgb, ancho, alto);
    if aplicada {
        None
    } else {
        aviso
    }
}

/// JPEG con SMask (v0.43, punto D): decodifica el JPEG a RGB,
/// compone la máscara sobre blanco y re-codifica a PNG. RGB, gris
/// y CMYK/YCCK (v0.45: antes el CMYK caía al camino de siempre y la
/// máscara quedaba sin componer, con aviso — era la única ruta
/// terminal que aún ignoraba la SMask). None si no se pudo
/// decodificar o componer.
fn jpeg_con_smask_a_png(
    doc: &Document,
    dict: &Dictionary,
    datos: &[u8],
    indice_filtro: usize,
) -> Option<Vec<u8>> {
    let mut dec = jpeg_decoder::Decoder::new(Cursor::new(datos));
    dec.read_info().ok()?;
    let info = dec.info()?;
    let (ancho, alto) = (info.width as u32, info.height as u32);
    if ancho == 0 || alto == 0 {
        return None;
    }
    let mut rgb = match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 => {
            let grises = dec.decode().ok()?;
            if grises.len() != ancho as usize * alto as usize {
                return None;
            }
            grises.iter().flat_map(|g| [*g, *g, *g]).collect()
        }
        jpeg_decoder::PixelFormat::RGB24 => dec.decode().ok()?,
        // CMYK/YCCK (v0.45): las muestras crudas se convierten con
        // la misma matemática que `convertir_jpeg_cmyk_a_rgb` (G1 o
        // CMYK plano, según APP14/ColorTransform) y la máscara se
        // compone sobre ese RGB.
        jpeg_decoder::PixelFormat::CMYK32 => {
            let (rgb4, w4, h4) = jpeg_4comp_a_rgb(doc, dict, datos, indice_filtro)?;
            if w4 != ancho || h4 != alto {
                return None;
            }
            rgb4
        }
        _ => return None,
    };
    if rgb.len() != ancho as usize * alto as usize * 3 {
        return None;
    }
    let (aplicada, _) = componer_smask_sobre_blanco(doc, dict, &mut rgb, ancho, alto);
    if !aplicada {
        return None;
    }
    codificar_png(&rgb, ancho, alto).ok()
}

pub(crate) fn decodificar_imagen_datos(
    doc: &Document,
    dict: &Dictionary,
    contenido: &[u8],
    nombre: &str,
    // Color no-trazado vigente al pintar la imagen (v0.43, punto 6):
    // una ImageMask es una plantilla de 1 bit que se pinta con este
    // color. None = se desconoce (solo lo usa la sonda previa); se
    // usa negro con aviso, nunca se descarta en silencio.
    color_mascara: Option<(u8, u8, u8)>,
) -> Result<(Vec<u8>, FormatoImagen, Option<String>), String> {
    let ancho = dict_get(dict, b"Width")
        .and_then(|v| v.as_float().ok())
        .unwrap_or(0.0) as u32;
    let alto = dict_get(dict, b"Height")
        .and_then(|v| v.as_float().ok())
        .unwrap_or(0.0) as u32;
    if ancho == 0 || alto == 0 {
        return Err("dimensiones de imagen inválidas".to_string());
    }
    let es_mascara = dict_get(dict, b"ImageMask")
        .and_then(|v| v.as_bool().ok())
        .unwrap_or(false);
    if es_mascara {
        // (v0.43, punto 6) Plantilla ImageMask: se convierte, no se
        // descarta. Las 9 del Cosmos (pp. 1-4) son CCITT G4 de 1 bit.
        // (v0.43, punto 6b) La máscara sale como PNG RGBA: lo que no
        // pinta es transparente, no blanco (ver `decodificar_mascara`).
        let (rgba, aviso_m) =
            decodificar_mascara(doc, dict, contenido, ancho, alto, color_mascara)?;
        let png = codificar_png_rgba(&rgba, ancho, alto)
            .map_err(|e| format!("no se pudo codificar PNG: {}", e))?;
        return Ok((png, FormatoImagen::Png, aviso_m));
    }
    let aviso_smask = if dict.get(b"SMask").is_ok() {
        Some(format!(
            "Imagen {}: su transparencia (SMask) no se conservó",
            nombre
        ))
    } else {
        None
    };
    let filtros = filtros_de(dict);
    // Filtro terminal (formato de imagen): el último de la cadena que
    // produce datos de imagen. Los filtros anteriores se pelan (p. ej.
    // ASCII85 antes de DCT, o LZW antes de CCITT).
    let terminal = filtros.iter().rposition(|f| {
        matches!(
            f.as_str(),
            "JPXDecode" | "CCITTFaxDecode" | "CCF" | "JBIG2Decode" | "DCTDecode" | "DCT"
        )
    });
    if let Some(pos) = terminal {
        let datos = if pos == 0 {
            contenido.to_vec()
        } else {
            pelar_filtros(contenido, &filtros[..pos], dict)
                .map_err(|e| format!("no se pudieron pelar los filtros previos: {}", e))?
        };
        match filtros[pos].as_str() {
            // JPEG 2000: se decodifica con jpeg2k (puerto puro en Rust
            // de OpenJPEG) y se re-codifica a PNG, que es lo que el
            // .docx lleva.
            "JPXDecode" => {
                let (mut rgb_bytes, w, h) = decodificar_jpx(&datos, nombre)?;
                let aviso = aviso_smask_compuesta(doc, dict, &mut rgb_bytes, w, h, aviso_smask);
                let png = codificar_png(&rgb_bytes, w, h)
                    .map_err(|e| format!("no se pudo codificar PNG: {}", e))?;
                return Ok((png, FormatoImagen::Png, aviso));
            }
            // Fax CCITT (G3/G4): decodificador puro en Rust (hayro-ccitt).
            "CCITTFaxDecode" | "CCF" => {
                let (mut rgb_bytes, w, h) = decodificar_ccitt(&datos, dict, ancho, alto, pos)?;
                let aviso = aviso_smask_compuesta(doc, dict, &mut rgb_bytes, w, h, aviso_smask);
                let png = codificar_png(&rgb_bytes, w, h)
                    .map_err(|e| format!("no se pudo codificar PNG: {}", e))?;
                return Ok((png, FormatoImagen::Png, aviso));
            }
            // JBIG2: decodificador puro en Rust (hayro-jbig2). El flujo
            // del PDF lleva los segmentos incrustados (Anexo D.3) y los
            // globales opcionales van en DecodeParms/JBIG2Globals.
            "JBIG2Decode" => {
                let (mut rgb_bytes, w, h) = decodificar_jbig2(doc, &datos, dict, ancho, alto, pos)?;
                let aviso = aviso_smask_compuesta(doc, dict, &mut rgb_bytes, w, h, aviso_smask);
                let png = codificar_png(&rgb_bytes, w, h)
                    .map_err(|e| format!("no se pudo codificar PNG: {}", e))?;
                return Ok((png, FormatoImagen::Png, aviso));
            }
            // JPEG: los bytes son el JPEG tal cual, SALVO que sea
            // CMYK/YCCK (v0.37): entonces se decodifica con nuestra
            // propia matemática y se guarda como JPEG RGB, porque
            // Word/WPS/LibreOffice muestran el CMYK como negativo.
            _ => {
                let es_jpeg = |b: &[u8]| b.len() >= 2 && b[0] == 0xFF && b[1] == 0xD8;
                if es_jpeg(&datos) {
                    // SMask sobre JPEG RGB (v0.43, punto D; v0.45
                    // también CMYK/YCCK): se decodifica, se compone
                    // sobre blanco y se guarda como PNG; si no se
                    // puede, cae al comportamiento de siempre y queda
                    // el aviso.
                    if dict.get(b"SMask").is_ok() {
                        if let Some(png) = jpeg_con_smask_a_png(doc, dict, &datos, pos) {
                            return Ok((png, FormatoImagen::Png, None));
                        }
                    }
                    if let Some(rgb_jpeg) =
                        convertir_jpeg_cmyk_a_rgb(doc, dict, &datos, pos)
                    {
                        return Ok((rgb_jpeg, FormatoImagen::Jpeg, aviso_smask));
                    }
                    return Ok((datos, FormatoImagen::Jpeg, aviso_smask));
                }
                return Err("JPEG no reconocido (falta la marca FF D8)".to_string());
            }
        }
    }
    // Sin filtro terminal: muestras crudas (Flate, LZW, RunLength,
    // Brotli, ASCIIHex, ASCII85 o sin filtro) -> PNG. Los predictores
    // se leen del DecodeParms del filtro de muestras (el último de la
    // cadena que produce muestras).
    let muestras = pelar_filtros(contenido, &filtros, dict)
        .map_err(|e| format!("no se pudo decodificar: {}", e))?;
    let indice_muestra = filtros
        .iter()
        .rposition(|f| {
            matches!(
                f.as_str(),
                "FlateDecode" | "Fl" | "LZWDecode" | "LZW" | "BrotliDecode"
            )
        })
        .unwrap_or(0);
    let (mut rgb, relleno) = muestras_a_rgb(doc, dict, &muestras, ancho, alto, indice_muestra)?;
    // (v0.62, R27) Una imagen de muestras crudas con SMask también
    // compone su máscara sobre blanco, como las de filtro terminal:
    // antes solo estas quedaban con el aviso y la transparencia sin
    // componer (15 de OmniDocBench). Se compone ANTES del aviso de
    // relleno: si no, al aplicarse devolvería None y se perdería el
    // aviso de datos truncados.
    let aviso_smask = aviso_smask_compuesta(doc, dict, &mut rgb, ancho, alto, aviso_smask);
    // (v0.32) Datos truncados rellenados con ceros: se avisa en el
    // reporte (antes la imagen salía negra sin aviso). (v0.34) Además
    // queda en el log con su código E008 y el nombre de la imagen.
    let aviso = if relleno {
        log_aviso(
            Some(CodigoError::ImagenIncompleta),
            &format!("imagen {}", nombre),
            "faltaban datos y se rellenó con ceros (puede verse negra)",
        );
        let msg = format!(
            "Imagen {}: faltaban datos y se rellenó con ceros (puede verse negra)",
            nombre
        );
        Some(match aviso_smask {
            Some(previo) => format!("{}; {}", previo, msg),
            None => msg,
        })
    } else {
        aviso_smask
    };
    let png = codificar_png(&rgb, ancho, alto)
        .map_err(|e| format!("no se pudo codificar PNG: {}", e))?;
    Ok((png, FormatoImagen::Png, aviso))
}

/// (v0.42, punto 4) Píxeles máximos que se decodifican para recortar
/// una imagen al CropBox: por encima se conserva entera (regla
/// anterior) en vez de arriesgar la memoria con un ráster gigante
/// que hasta ahora pasaba por el motor sin decodificarse (JPEG tal
/// cual). Una foto de 50 MP ya es mucho más que cualquier figura de
/// un libro; el Cosmos no llega a 1 MP por imagen.
const MAX_PIXELES_RECORTE: u32 = 50_000_000;

/// (v0.42, punto 4) Número de componentes de un JPEG según su
/// segmento SOF (1 = gris, 3 = RGB, 4 = CMYK/YCCK). None si no es
/// JPEG o no se encuentra el SOF. Se caminan los marcadores como en
/// `transform_app14`: el SOF es 0xC0-0xCF salvo DHT (0xC4), JPG
/// (0xC8) y DAC (0xCC); el byte de componentes va tras precisión
/// (1), alto (2) y ancho (2).
fn jpeg_componentes(datos: &[u8]) -> Option<u8> {
    if datos.len() < 4 || datos[0] != 0xFF || datos[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 4 <= datos.len() {
        if datos[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = datos[i + 1];
        if m == 0xD8 || m == 0xD9 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([datos[i + 2], datos[i + 3]]) as usize;
        if len < 2 || i + 2 + len > datos.len() {
            return None;
        }
        if (0xC0..=0xCF).contains(&m) && ![0xC4, 0xC8, 0xCC].contains(&m) {
            if len < 8 {
                return None;
            }
            return Some(datos[i + 9]);
        }
        if m == 0xDA {
            return None;
        }
        i += 2 + len;
    }
    None
}

/// (v0.42, punto 4) Recorta el ráster de una imagen a su
/// intersección con el CropBox (regla general: vale para cualquier
/// imagen que cruce el borde visible, no solo para la Fig 1.2 del
/// Cosmos). `visible` es la intersección ya calculada, en puntos
/// (desde arriba). Devuelve true si recortó y actualizó `img`
/// (bytes, formato y geometría a la parte visible); false si la dejó
/// entera, con su tamaño declarado (comportamiento anterior).
///
/// Nunca tumba el documento: cualquier caso que no se puede recortar
/// con seguridad conserva la imagen entera — imagen rotada o con
/// sesgo (`ejes_alineados` falso: su retícula no es paralela a los
/// ejes y las fracciones por eje no valen), JPEG de 4 componentes
/// (CMYK/YCCK sin convertir: el decodificador genérico no garantiza
/// el color; los CMYK declarados ya vienen convertidos a RGB por
/// `convertir_jpeg_cmyk_a_rgb` y sí se recortan), bytes que no
/// decodifican, recorte de menos de 1 píxel, o ráster mayor que
/// `MAX_PIXELES_RECORTE`.
///
/// El recorte cubre de sobra medio píxel por lado (floor a la
/// izquierda/arriba, ceil a la derecha/abajo) para no dejar un filete
/// del vecino fuera; la geometría declarada es la intersección
/// exacta, así que el estiramiento residual es < 1 px. La
/// re-codificación conserva el formato guardado: PNG sigue PNG
/// (con alfa si la tiene) y JPEG se re-codifica a JPEG RGB calidad
/// 90, como ya hace la conversión CMYK de v0.37. Las imágenes
/// enteras dentro del CropBox no se tocan (ni bytes ni tamaño).
pub(crate) fn recortar_imagen_a_cropbox(
    img: &mut ImagenExtraida,
    visible: (f32, f32, f32, f32),
) -> bool {
    if !img.ejes_alineados {
        return false;
    }
    // CMYK sin convertir: fuera de la regla (ver arriba).
    if img.formato == FormatoImagen::Jpeg && jpeg_componentes(&img.datos) == Some(4) {
        return false;
    }
    let Ok(dinamica) = image::load_from_memory(&img.datos) else {
        return false;
    };
    let (ancho_px, alto_px) = (dinamica.width(), dinamica.height());
    if ancho_px == 0 || alto_px == 0 {
        return false;
    }
    if ancho_px.saturating_mul(alto_px) > MAX_PIXELES_RECORTE {
        return false;
    }
    // Fracciones visibles de la caja colocada (0 = borde izquierdo /
    // superior, 1 = borde derecho / inferior).
    let (vx0, vy0, vx1, vy1) = visible;
    let fx0 = ((vx0 - img.x) / img.ancho_pt).clamp(0.0, 1.0);
    let fx1 = ((vx1 - img.x) / img.ancho_pt).clamp(0.0, 1.0);
    let fy0 = ((vy0 - img.y) / img.alto_pt).clamp(0.0, 1.0);
    let fy1 = ((vy1 - img.y) / img.alto_pt).clamp(0.0, 1.0);
    if fx1 <= fx0 || fy1 <= fy0 {
        return false;
    }
    // Una escala negativa en la CTM espeja la imagen: el lado
    // visible en puntos es el contrario en píxeles.
    let (px0, px1) = if img.espejo_x {
        (
            ((1.0 - fx1) * ancho_px as f32).floor() as u32,
            ((1.0 - fx0) * ancho_px as f32).ceil() as u32,
        )
    } else {
        (
            (fx0 * ancho_px as f32).floor() as u32,
            (fx1 * ancho_px as f32).ceil() as u32,
        )
    };
    let (py0, py1) = if img.espejo_y {
        (
            ((1.0 - fy1) * alto_px as f32).floor() as u32,
            ((1.0 - fy0) * alto_px as f32).ceil() as u32,
        )
    } else {
        (
            (fy0 * alto_px as f32).floor() as u32,
            (fy1 * alto_px as f32).ceil() as u32,
        )
    };
    let (px0, px1) = (px0.min(ancho_px), px1.min(ancho_px));
    let (py0, py1) = (py0.min(alto_px), py1.min(alto_px));
    if px1 <= px0 || py1 <= py0 {
        return false;
    }
    // Recorte de menos de 1 px en algún eje (o que no corta nada):
    // no merece re-codificar; se deja entera.
    if px0 == 0 && py0 == 0 && px1 == ancho_px && py1 == alto_px {
        return false;
    }
    let (cw, ch) = (px1 - px0, py1 - py0);
    let nuevos: Vec<u8> = match img.formato {
        FormatoImagen::Png => {
            if dinamica.color().has_alpha() {
                let rgba = image::imageops::crop_imm(&dinamica.to_rgba8(), px0, py0, cw, ch)
                    .to_image();
                let mut buf = Vec::new();
                {
                    use image::ImageEncoder;
                    let enc = image::codecs::png::PngEncoder::new(&mut buf);
                    if enc
                        .write_image(rgba.as_raw(), cw, ch, image::ColorType::Rgba8)
                        .is_err()
                    {
                        return false;
                    }
                }
                buf
            } else {
                let rgb =
                    image::imageops::crop_imm(&dinamica.to_rgb8(), px0, py0, cw, ch).to_image();
                match codificar_png(rgb.as_raw(), cw, ch) {
                    Ok(b) => b,
                    Err(_) => return false,
                }
            }
        }
        FormatoImagen::Jpeg => {
            let rgb =
                image::imageops::crop_imm(&dinamica.to_rgb8(), px0, py0, cw, ch).to_image();
            let mut buf = Vec::new();
            {
                let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90);
                if enc
                    .encode(rgb.as_raw(), cw, ch, image::ColorType::Rgb8)
                    .is_err()
                {
                    return false;
                }
            }
            buf
        }
    };
    img.datos = nuevos;
    img.x = vx0;
    img.y = vy0;
    img.ancho_pt = vx1 - vx0;
    img.alto_pt = vy1 - vy0;
    true
}

#[cfg(test)]
mod pruebas_smask_terminal {
    use super::*;
    use lopdf::{Dictionary, Document, Object, Stream};

    fn jpeg_prueba() -> Vec<u8> {
        // 4×2 RGB: izquierda roja, derecha verde.
        let mut rgb = Vec::new();
        for _ in 0..2 {
            rgb.extend_from_slice(&[255, 0, 0, 255, 0, 0, 0, 255, 0, 0, 255, 0]);
        }
        let mut buf = Vec::new();
        {
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 95);
            enc.encode(&rgb, 4, 2, image::ColorType::Rgb8).unwrap();
        }
        buf
    }

    #[test]
    fn jpeg_con_smask_transparente_sale_blanco_no_negro() {
        // (v0.43, punto D) JPEG DCT con SMask: la mitad transparente
        // (alfa 0) se compone sobre blanco, no sale negra; la mitad
        // opaca conserva su color. Antes la máscara se ignoraba y el
        // JPEG se copiaba tal cual (el visor lo mostraba negro donde
        // el alfa era 0).
        let mut doc = Document::new();
        let mut dict_s = Dictionary::new();
        dict_s.set(b"Width", Object::Integer(4));
        dict_s.set(b"Height", Object::Integer(2));
        dict_s.set(b"BitsPerComponent", Object::Integer(8));
        dict_s.set(b"ColorSpace", Object::Name(b"DeviceGray".to_vec()));
        let alfa = vec![0u8, 0, 255, 255, 0, 0, 255, 255];
        let id_smask = doc.add_object(Object::Stream(Stream::new(dict_s, alfa)));
        let mut dict = Dictionary::new();
        dict.set(b"Width", Object::Integer(4));
        dict.set(b"Height", Object::Integer(2));
        dict.set(b"BitsPerComponent", Object::Integer(8));
        dict.set(b"ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
        dict.set(b"Filter", Object::Name(b"DCTDecode".to_vec()));
        dict.set(b"SMask", Object::Reference(id_smask));
        let jpeg = jpeg_prueba();
        let (png, formato, aviso) =
            decodificar_imagen_datos(&doc, &dict, &jpeg, "prueba", None).unwrap();
        assert_eq!(formato, FormatoImagen::Png);
        assert!(aviso.is_none(), "aviso={aviso:?}");
        let img = image::load_from_memory(&png).unwrap().to_rgb8();
        assert_eq!((img.width(), img.height()), (4, 2));
        // Mitad izquierda (alfa 0): blanca.
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let p = img.get_pixel(x, y);
            assert!(p[0] > 240 && p[1] > 240 && p[2] > 240, "pixel ({x},{y})={p:?}");
        }
        // Mitad derecha (alfa 255): verde (JPEG con pérdida: tolerancia).
        for (x, y) in [(2, 0), (3, 0), (2, 1), (3, 1)] {
            let p = img.get_pixel(x, y);
            assert!(p[1] > 150 && p[0] < 100, "pixel ({x},{y})={p:?}");
        }
    }

    #[test]
    fn jpeg_sin_smask_se_copia_tal_cual() {
        // Sin SMask el JPEG RGB se copia tal cual, sin aviso.
        let doc = Document::new();
        let mut dict = Dictionary::new();
        dict.set(b"Width", Object::Integer(4));
        dict.set(b"Height", Object::Integer(2));
        dict.set(b"BitsPerComponent", Object::Integer(8));
        dict.set(b"ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
        dict.set(b"Filter", Object::Name(b"DCTDecode".to_vec()));
        let jpeg = jpeg_prueba();
        let (datos, formato, aviso) =
            decodificar_imagen_datos(&doc, &dict, &jpeg, "prueba", None).unwrap();
        assert_eq!(formato, FormatoImagen::Jpeg);
        assert!(aviso.is_none());
        assert_eq!(datos, jpeg);
    }

    #[test]
    fn jpeg_cmyk_con_smask_se_compone_sobre_blanco() {
        // (v0.45) JPEG YCCK (APP14=2, fixture Fig 1.3) con SMask:
        // antes la máscara se ignoraba (jpeg_con_smask_a_png solo
        // aceptaba RGB y gris) y la imagen caía a la conversión
        // CMYK sin componer, con aviso; ahora se convierte a RGB
        // con G1, se compone la máscara y sale PNG sin aviso. La
        // mitad transparente sale blanca y la opaca conserva el
        // azul claro de la Fig 1.3.
        let mut doc = Document::new();
        let mut dict_s = Dictionary::new();
        dict_s.set(b"Width", Object::Integer(331));
        dict_s.set(b"Height", Object::Integer(122));
        dict_s.set(b"BitsPerComponent", Object::Integer(8));
        dict_s.set(b"ColorSpace", Object::Name(b"DeviceGray".to_vec()));
        let mut alfa = Vec::with_capacity(331 * 122);
        for _ in 0..122 {
            for x in 0..331 {
                alfa.push(if x < 165 { 0u8 } else { 255u8 });
            }
        }
        let id_smask = doc.add_object(Object::Stream(Stream::new(dict_s, alfa)));
        let mut dict = Dictionary::new();
        dict.set(b"Width", Object::Integer(331));
        dict.set(b"Height", Object::Integer(122));
        dict.set(b"BitsPerComponent", Object::Integer(8));
        dict.set(b"ColorSpace", Object::Name(b"DeviceCMYK".to_vec()));
        dict.set(b"Filter", Object::Name(b"DCTDecode".to_vec()));
        dict.set(b"SMask", Object::Reference(id_smask));
        let jpeg = include_bytes!("../prueba/fixtures-cmyk/fig13-cmyk.jpg");
        let (png, formato, aviso) =
            decodificar_imagen_datos(&doc, &dict, jpeg, "prueba", None).unwrap();
        assert_eq!(formato, FormatoImagen::Png);
        assert!(aviso.is_none(), "aviso={aviso:?}");
        let img = image::load_from_memory(&png).unwrap().to_rgb8();
        assert_eq!((img.width(), img.height()), (331, 122));
        // Mitad izquierda (alfa 0): blanca.
        for (x, y) in [(0, 0), (100, 60), (164, 121)] {
            let p = img.get_pixel(x, y);
            assert!(p[0] > 240 && p[1] > 240 && p[2] > 240, "pixel ({x},{y})={p:?}");
        }
        // Mitad derecha (alfa 255): azul claro de la Fig 1.3
        // (media ~198,210,221 en el render de Poppler).
        let (mut sr, mut sg, mut sb, mut n) = (0u64, 0u64, 0u64, 0u64);
        for y in 0..122 {
            for x in 165..331 {
                let p = img.get_pixel(x, y);
                sr += p[0] as u64;
                sg += p[1] as u64;
                sb += p[2] as u64;
                n += 1;
            }
        }
        let (r, g, b) = (sr / n, sg / n, sb / n);
        assert!(
            r > 120 && r < 240 && g > 120 && b > r,
            "media derecha=({r},{g},{b})"
        );
    }
    #[test]
    fn r27_muestras_crudos_con_smask_se_compone_sobre_blanco() {
        // (v0.62, R27) Imagen Flate de muestras crudas con SMask
        // (el caso de las 15 de OmniDocBench): antes la máscara se
        // ignoraba y quedaba el aviso «su transparencia (SMask) no
        // se conservó»; ahora se compone sobre blanco como en los
        // caminos de filtro terminal y no hay aviso.
        use std::io::Write as _;
        let mut doc = Document::new();
        let mut dict_s = Dictionary::new();
        dict_s.set(b"Width", Object::Integer(4));
        dict_s.set(b"Height", Object::Integer(2));
        dict_s.set(b"BitsPerComponent", Object::Integer(8));
        dict_s.set(b"ColorSpace", Object::Name(b"DeviceGray".to_vec()));
        let alfa = vec![0u8, 0, 255, 255, 0, 0, 255, 255];
        let id_smask = doc.add_object(Object::Stream(Stream::new(dict_s, alfa)));
        let mut dict = Dictionary::new();
        dict.set(b"Width", Object::Integer(4));
        dict.set(b"Height", Object::Integer(2));
        dict.set(b"BitsPerComponent", Object::Integer(8));
        dict.set(b"ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
        dict.set(b"Filter", Object::Name(b"FlateDecode".to_vec()));
        dict.set(b"SMask", Object::Reference(id_smask));
        let mut rgb = Vec::new();
        for _ in 0..2 {
            rgb.extend_from_slice(&[255, 0, 0, 255, 0, 0, 0, 255, 0, 0, 255, 0]);
        }
        let mut comp =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        comp.write_all(&rgb).unwrap();
        let flate = comp.finish().unwrap();
        let (png, formato, aviso) =
            decodificar_imagen_datos(&doc, &dict, &flate, "prueba", None).unwrap();
        assert_eq!(formato, FormatoImagen::Png);
        assert!(aviso.is_none(), "aviso={aviso:?}");
        let img = image::load_from_memory(&png).unwrap().to_rgb8();
        assert_eq!((img.width(), img.height()), (4, 2));
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let p = img.get_pixel(x, y);
            assert!(p[0] > 240 && p[1] > 240 && p[2] > 240, "pixel ({x},{y})={p:?}");
        }
        for (x, y) in [(2, 0), (3, 0), (2, 1), (3, 1)] {
            let p = img.get_pixel(x, y);
            assert_eq!((*p).0, [0, 255, 0], "pixel ({x},{y})={p:?}");
        }
    }
}

#[cfg(test)]
mod pruebas_mascara {
    use super::*;
    use lopdf::{Dictionary, Document, Object};

    #[test]
    fn mascara_sale_rgba_con_transparencia() {
        // (v0.43, punto 6b) Una ImageMask de 2×2 sin filtro, muestras
        // [0,1,1,0] (0 pinta): los píxeles que pintan salen con el
        // color y alfa 255, y los que no pintan salen transparentes
        // (alfa 0), no blancos opacos. Con fondo blanco, los logos de
        // la contraportada del Cosmos salían en una caja blanca sobre
        // el fondo gris.
        let mut dict = Dictionary::new();
        dict.set("BitsPerComponent", Object::Integer(1));
        let doc = Document::new();
        let (rgba, _) =
            decodificar_mascara(&doc, &dict, &[0b0110_0000], 2, 2, Some((10, 20, 30)))
                .expect("debe decodificar");
        assert_eq!(
            rgba,
            vec![
                10, 20, 30, 255, // muestra 0: pinta
                255, 255, 255, 0, // muestra 1: transparente
                255, 255, 255, 0, // muestra 1: transparente
                10, 20, 30, 255, // muestra 0: pinta
            ]
        );
        // El PNG codificado es RGBA (color 6 en el IHDR) y conserva
        // el alfa.
        let png = codificar_png_rgba(&rgba, 2, 2).expect("debe codificar");
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        // IHDR: ancho 2, alto 2, profundidad 8, tipo de color 6 (RGBA).
        assert_eq!(&png[16..24], &[0, 0, 0, 2, 0, 0, 0, 2]);
        assert_eq!(png[24], 8, "profundidad 8");
        assert_eq!(png[25], 6, "tipo de color RGBA");
    }
}
