//! Pdf entrada filtros (v0.41, punto 5).
//!
//! Código movido sin cambios desde src/pdf_entrada.rs; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use lopdf::{Dictionary, Document, Object};
use std::error::Error;
use crate::pdf_entrada_texto::{Token, Tokenizador};
use crate::pdf_entrada_color::{
    EspacioMuestras, componentes_de, componentes_muestras_a_rgb, espacio_muestras, evaluar_funcion,
    lab_a_rgb,
    numeros_array,
};
use crate::pdf_reparacion::{dict_get, nombre_a_str, resolver};

/// Nombres de filtro de un stream de imagen (en orden).
pub(crate) fn filtros_de(dict: &Dictionary) -> Vec<String> {
    match dict.get(b"Filter") {
        Ok(Object::Name(n)) => vec![String::from_utf8_lossy(n).into_owned()],
        Ok(Object::Array(arr)) => arr.iter().map(nombre_a_str).collect(),
        _ => Vec::new(),
    }
}

/// Parámetros de decodificación del filtro FlateDecode:
/// (predictor, colores, columnas, bits por componente). Los tres últimos
/// son None si el DecodeParms no los trae: entonces valen los de la
/// propia imagen (su ancho, su BitsPerComponent y los componentes de su
/// espacio de color). El 1 que la especificación pone como defecto NO
/// vale aquí: con columnas=1 y bpc=1 una imagen RGB de 1000 px se
/// decodificaría con 1 byte por fila y saldría negra.
pub(crate) fn parametros_flate(
    dict: &Dictionary,
    indice_flate: usize,
) -> (i32, Option<u32>, Option<u32>, Option<u32>) {
    let mut predictor = 1i32;
    let mut colores: Option<u32> = None;
    let mut columnas: Option<u32> = None;
    let mut bpc: Option<u32> = None;
    let parms = match dict.get(b"DecodeParms") {
        Ok(Object::Array(arr)) => arr.get(indice_flate).cloned(),
        Ok(o) => Some(o.clone()),
        Err(_) => None,
    };
    if let Some(Object::Dictionary(d)) = parms {
        if let Ok(v) = d.get(b"Predictor") {
            predictor = v.as_float().unwrap_or(1.0) as i32;
        }
        if let Ok(v) = d.get(b"Colors") {
            colores = Some(v.as_float().unwrap_or(1.0) as u32);
        }
        if let Ok(v) = d.get(b"Columns") {
            columnas = Some(v.as_float().unwrap_or(1.0) as u32);
        }
        if let Ok(v) = d.get(b"BitsPerComponent") {
            bpc = Some(v.as_float().unwrap_or(1.0) as u32);
        }
    }
    (predictor, colores, columnas, bpc)
}

/// Predictor Paeth (PNG).
pub(crate) fn paeth(a: i32, b: i32, c: i32) -> i32 {
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Deshace los predictores de una imagen FlateDecode.
/// Devuelve las muestras sin comprimir (bpc por componente, empaquetadas).
pub(crate) fn deshacer_predictores(
    datos: &[u8],
    ancho_px: u32,
    alto_px: u32,
    componentes: u32,
    bpc: u32,
    predictor: i32,
) -> Result<Vec<u8>, String> {
    // (v0.32) Aritmética comprobada: ancho*componentes*bpc en u32 se
    // desborda con dimensiones declaradas gigantes, y la reserva sin
    // tope puede matar el proceso. Tope: 512 MB, como RunLength y LZW.
    let bytes_fila = ((ancho_px as u64 * componentes as u64 * bpc as u64 + 7) / 8) as usize;
    if bytes_fila == 0 {
        return Err("ancho de imagen inválido".to_string());
    }
    let total = bytes_fila
        .checked_mul(alto_px as usize)
        .ok_or("dimensiones de imagen inválidas".to_string())?;
    if total > 512 * 1024 * 1024 {
        return Err("imagen demasiado grande (más de 512 MB de muestras)".to_string());
    }
    let mut out = Vec::with_capacity(total);
    if predictor == 1 {
        // Sin predictor.
        let n = total;
        out.extend_from_slice(&datos[..datos.len().min(n)]);
        while out.len() < n {
            out.push(255);
        }
        return Ok(out);
    }
    if predictor == 2 {
        // TIFF: diferencia horizontal por componente (sin byte de filtro).
        let bpp = ((componentes * bpc + 7) / 8).max(1) as usize;
        let mut fila = 0usize;
        let mut pos = 0usize;
        while fila < alto_px as usize && pos + bytes_fila <= datos.len() {
            let mut decod: Vec<u8> = datos[pos..pos + bytes_fila].to_vec();
            for i in bpp..bytes_fila {
                decod[i] = decod[i].wrapping_add(decod[i - bpp]);
            }
            out.extend_from_slice(&decod);
            pos += bytes_fila;
            fila += 1;
        }
        while out.len() < total {
            out.push(255);
        }
        return Ok(out);
    }
    if !(10..=15).contains(&predictor) {
        return Err(format!("predictor {} no soportado", predictor));
    }
    // Predictores PNG: cada fila lleva un byte de filtro.
    let bpp = ((componentes * bpc + 7) / 8).max(1) as usize;
    let mut pos = 0usize;
    let mut fila_ant: Vec<u8> = vec![0; bytes_fila];
    for _ in 0..alto_px as usize {
        if pos + 1 + bytes_fila > datos.len() {
            break;
        }
        let filtro = datos[pos];
        pos += 1;
        let cruda = &datos[pos..pos + bytes_fila];
        pos += bytes_fila;
        let mut decod = vec![0u8; bytes_fila];
        for i in 0..bytes_fila {
            let a = if i >= bpp { decod[i - bpp] as i32 } else { 0 };
            let b = fila_ant[i] as i32;
            let c = if i >= bpp { fila_ant[i - bpp] as i32 } else { 0 };
            let v = cruda[i] as i32;
            decod[i] = match filtro {
                0 => v as u8,
                1 => (v + a) as u8,
                2 => (v + b) as u8,
                3 => (v + (a + b) / 2) as u8,
                4 => (v + paeth(a, b, c)) as u8,
                _ => return Err(format!("filtro PNG {} no soportado", filtro)),
            };
        }
        out.extend_from_slice(&decod);
        fila_ant = decod;
    }
    while out.len() < total {
        out.push(255);
    }
    Ok(out)
}

// ---- movido desde src/pdf_entrada.rs (v0.41, punto 5) ----
/// Desempaqueta muestras de bpc bits (1, 2, 4, 8 o 16) a bytes de 8 bits.
/// Devuelve (bytes, rellenado): rellenado es true si faltaban datos y
/// se completó con ceros (v0.32: antes era una pérdida silenciosa que
/// dejaba la imagen negra sin aviso; ahora se avisa en el reporte).
pub(crate) fn desempaquetar(muestras: &[u8], bpc: u32, total: usize) -> (Vec<u8>, bool) {
    let mut out = Vec::with_capacity(total);
    let mut rellenado = false;
    match bpc {
        8 => {
            out.extend_from_slice(&muestras[..muestras.len().min(total)]);
        }
        16 => {
            for i in 0..total {
                if i * 2 < muestras.len() {
                    out.push(muestras[i * 2]);
                } else {
                    out.push(0);
                    rellenado = true;
                }
            }
        }
        1 | 2 | 4 => {
            let mascara = (1u16 << bpc) - 1;
            let maximo = mascara as u8;
            let mut bitpos = 0usize;
            for _ in 0..total {
                if bitpos / 8 >= muestras.len() {
                    rellenado = true;
                }
                let byte = muestras.get(bitpos / 8).copied().unwrap_or(0);
                let despl = 8 - bpc as usize - (bitpos % 8);
                let v = (byte >> despl) & (mascara as u8);
                // Escala al rango 0-255.
                out.push(if maximo == 0 {
                    0
                } else {
                    (v as u16 * 255 / maximo as u16) as u8
                });
                bitpos += bpc as usize;
            }
        }
        _ => {}
    }
    while out.len() < total {
        out.push(0);
        rellenado = true;
    }
    (out, rellenado)
}

/// Tope de salida descomprimida (v0.32): 512 MB, igual que RunLength
/// y LZW. Un stream malicioso o corrupto no puede matar el proceso
/// por falta de memoria.
pub(crate) const MAX_DESCOMPRIMIDO: u64 = 512 * 1024 * 1024;

/// Descomprime bytes FlateDecode (zlib) sin pasar por lopdf: lopdf se
/// niega a descomprimir streams de imagen (Subtype /Image).
pub(crate) fn descomprimir_zlib(datos: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let dec = flate2::read::ZlibDecoder::new(datos);
    let mut out = Vec::new();
    // Se lee un byte más que el tope para detectar que se pasó de él.
    dec.take(MAX_DESCOMPRIMIDO + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("zlib: {}", e))?;
    if out.len() as u64 > MAX_DESCOMPRIMIDO {
        return Err("zlib: salida mayor de 512 MB".to_string());
    }
    Ok(out)
}

/// Decodifica ASCIIHexDecode: dos dígitos hexadecimales por byte; los
/// blancos se ignoran, '>' termina el flujo y un dígito impar se
/// rellena con 0 (v0.18).
pub(crate) fn decodificar_ascii_hex(datos: &[u8]) -> Result<Vec<u8>, String> {
    let mut salida = Vec::new();
    let mut medio: Option<u8> = None;
    for &b in datos {
        if b == b'>' {
            break;
        }
        if b.is_ascii_whitespace() {
            continue;
        }
        let d = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => return Err(format!("carácter ASCIIHex inválido: {}", b as char)),
        };
        match medio {
            None => medio = Some(d),
            Some(alto) => {
                salida.push((alto << 4) | d);
                medio = None;
            }
        }
    }
    if let Some(alto) = medio {
        salida.push(alto << 4);
    }
    Ok(salida)
}

/// Decodifica RunLengthDecode (PackBits, v0.18): 0-127 = los
/// siguientes n+1 bytes literales; 129-255 = repetir el siguiente
/// byte 257-n veces; 128 = fin del flujo.
pub(crate) fn decodificar_run_length(datos: &[u8]) -> Result<Vec<u8>, String> {
    let mut salida = Vec::new();
    let mut i = 0usize;
    while i < datos.len() {
        let n = datos[i] as usize;
        i += 1;
        if n == 128 {
            break;
        }
        if n < 128 {
            let cantidad = n + 1;
            if i + cantidad > datos.len() {
                return Err("RunLength: literal truncado".to_string());
            }
            salida.extend_from_slice(&datos[i..i + cantidad]);
            i += cantidad;
        } else {
            let cantidad = 257 - n;
            if i >= datos.len() {
                return Err("RunLength: repetición truncada".to_string());
            }
            let b = datos[i];
            i += 1;
            salida.extend(std::iter::repeat(b).take(cantidad));
        }
        if salida.len() > 512 * 1024 * 1024 {
            return Err("RunLength: salida mayor de 512 MB".to_string());
        }
    }
    Ok(salida)
}

/// Decodifica LZWDecode (v0.18, puro Rust, misma semántica que el
/// TIFF/PDF con EarlyChange: códigos de 9 a 12 bits, el bit más
/// significativo primero; 256 = limpiar tabla, 257 = fin de datos).
/// EarlyChange se lee del DecodeParms del filtro (1 por defecto): con
/// 1, el ancho del código crece cuando el siguiente código libre es
/// 2^ancho - 1; con 0, cuando llega a 2^ancho. La tabla guarda cada
/// entrada como (código previo, último byte) para no clonar cadenas.
pub(crate) fn decodificar_lzw(
    datos: &[u8],
    dict: &Dictionary,
    indice: usize,
) -> Result<Vec<u8>, String> {
    let early_change = parametros_de_filtro(dict, indice)
        .as_ref()
        .and_then(|d| d.get(b"EarlyChange").ok())
        .and_then(|v| v.as_float().ok())
        .map(|v| v != 0.0)
        .unwrap_or(true);
    // Lector de bits, el más significativo primero.
    let mut bit_pos = 0usize;
    let total_bits = datos.len() * 8;
    let mut leer_codigo = |ancho: u32| -> Option<u32> {
        if bit_pos + ancho as usize > total_bits {
            return None;
        }
        let mut valor = 0u32;
        for _ in 0..ancho {
            let byte = datos[bit_pos / 8];
            let bit = (byte >> (7 - (bit_pos % 8))) & 1;
            valor = (valor << 1) | bit as u32;
            bit_pos += 1;
        }
        Some(valor)
    };
    // Reconstruye la cadena de un código caminando hacia atrás por la
    // tabla; devuelve (cadena, primer byte).
    fn reconstruir_lzw(tabla: &[(u32, u8)], mut codigo: u32) -> (Vec<u8>, u8) {
        let mut al_reves: Vec<u8> = Vec::new();
        while codigo >= 258 {
            let (previo, ultimo) = tabla[(codigo - 258) as usize];
            al_reves.push(ultimo);
            codigo = previo;
        }
        let primero = codigo as u8;
        al_reves.push(primero);
        al_reves.reverse();
        (al_reves, primero)
    }
    let mut tabla: Vec<(u32, u8)> = Vec::with_capacity(4096);
    let mut ancho = 9u32;
    let mut siguiente = 258u32;
    let mut salida: Vec<u8> = Vec::new();
    let mut previo: Option<u32> = None;
    let mut previo_primero = 0u8;
    loop {
        let codigo = match leer_codigo(ancho) {
            Some(c) => c,
            None => break,
        };
        if codigo == 256 {
            tabla.clear();
            ancho = 9;
            siguiente = 258;
            previo = None;
            continue;
        }
        if codigo == 257 {
            break;
        }
        // Cadena del código (literal, de tabla, o caso KwKwK).
        let (cadena, primero) = if codigo < 256 {
            (vec![codigo as u8], codigo as u8)
        } else if codigo < siguiente {
            reconstruir_lzw(&tabla, codigo)
        } else if codigo == siguiente {
            match previo {
                Some(_) => {
                    let (mut cadena, _) = reconstruir_lzw(&tabla, previo.unwrap());
                    cadena.push(previo_primero);
                    (cadena, previo_primero)
                }
                None => return Err("LZW: código fuera de tabla sin previo".to_string()),
            }
        } else {
            return Err(format!("LZW: código inválido {}", codigo));
        };
        salida.extend_from_slice(&cadena);
        if salida.len() > 512 * 1024 * 1024 {
            return Err("LZW: salida mayor de 512 MB".to_string());
        }
        // Nueva entrada: la cadena previa + el primer byte de esta.
        if let Some(p) = previo {
            if siguiente < 4096 {
                tabla.push((p, primero));
                siguiente += 1;
                let limite = if early_change {
                    (1u32 << ancho) - 1
                } else {
                    1u32 << ancho
                };
                if siguiente == limite && ancho < 12 {
                    ancho += 1;
                }
            }
        }
        previo = Some(codigo);
        previo_primero = primero;
    }
    Ok(salida)
}

/// Decodifica BrotliDecode (v0.18) con el crate brotli-decompressor
/// (Rust puro, v0.32): el dlopen de libbrotlidec.so.1 casi seguro
/// falla en Android, donde las apps no pueden cargar esa librería.
/// Con el mismo tope de 512 MB que el resto de decodificadores.
pub(crate) fn decodificar_brotli(datos: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut entrada: &[u8] = datos;
    let dec = brotli_decompressor::Decompressor::new(&mut entrada, 4096);
    let mut out = Vec::new();
    // Se lee un byte más que el tope para detectar que se pasó de él.
    dec.take(MAX_DESCOMPRIMIDO + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("Brotli: {}", e))?;
    if out.len() as u64 > MAX_DESCOMPRIMIDO {
        return Err("Brotli: salida mayor de 512 MB".to_string());
    }
    Ok(out)
}

/// Compone la máscara de suavizado (SMask) de una imagen sobre
/// blanco (v0.43, punto D): el alfa se mezcla con blanco, nunca se
/// trata como negro (antes, en los caminos con filtro terminal, la
/// máscara se ignoraba y la zona transparente salía como rectángulo
/// negro). Vale para cualquier imagen RGB de 8 bits ya decodificada
/// (muestras crudas, JPX, CCITT, JBIG2 o JPEG): la máscara suele ser
/// FlateDecode y se pela su propia cadena de filtros; si no se puede
/// decodificar se usa su contenido crudo, y si ni así se puede se
/// deja la imagen como está. Devuelve (aplicada, rellenada):
/// aplicada = la máscara se decodificó y se compuso; rellenada = sus
/// datos venían truncados y se completaron con ceros.
///
/// (v0.45) La composición respeta el diccionario propio de la
/// máscara: /Decode (por defecto [0 1]; [1 0] invierte el alfa),
/// /Matte (si está, los colores de la imagen vienen
/// pre-multiplicados contra ese color y NO se multiplican por el
/// alfa otra vez: con mate negro el compuesto es
/// `muestra + 255·(1−alfa)`, no `muestra·alfa + 255·(1−alfa)`) y sus
/// propias Width/Height (si la máscara es más pequeña que la imagen
/// se escala al tamaño de esta por vecino más próximo; antes se
/// leía con las dimensiones de la imagen y el alfa quedaba
/// desalineado).
pub(crate) fn componer_smask_sobre_blanco(
    doc: &Document,
    dict: &Dictionary,
    rgb: &mut [u8],
    ancho: u32,
    alto: u32,
) -> (bool, bool) {
    let mut rellenado_smask = false;
    let mut aplicada = false;
    if let Ok(obj_smask) = dict.get(b"SMask") {
        if let Some(res) = resolver(doc, obj_smask) {
            if let Ok(stream_s) = res.as_stream() {
                // La máscara suele ser FlateDecode; se pela su propia
                // cadena de filtros (v0.18) y si no se puede se usa el
                // contenido crudo.
                let dict_s = &stream_s.dict;
                let filtros_s = filtros_de(dict_s);
                let muestras_s = pelar_filtros(&stream_s.content, &filtros_s, dict_s)
                    .unwrap_or_else(|_| stream_s.content.clone());
                // Dimensiones propias de la máscara (v0.45): la
                // especificación permite que difieran de la imagen
                // base; en ese caso el alfa se escala al tamaño de
                // la imagen. Sin dimensiones válidas se usan las de
                // la imagen (comportamiento anterior).
                let ancho_s = dict_get(dict_s, b"Width")
                    .and_then(|v| v.as_float().ok())
                    .map(|v| v as u32)
                    .filter(|v| *v > 0)
                    .unwrap_or(ancho);
                let alto_s = dict_get(dict_s, b"Height")
                    .and_then(|v| v.as_float().ok())
                    .map(|v| v as u32)
                    .filter(|v| *v > 0)
                    .unwrap_or(alto);
                {
                    let bpc_s = dict_get(dict_s, b"BitsPerComponent")
                        .and_then(|v| v.as_float().ok())
                        .unwrap_or(8.0) as u32;
                    let idx_s = filtros_s
                        .iter()
                        .rposition(|f| {
                            matches!(
                                f.as_str(),
                                "FlateDecode" | "Fl" | "LZWDecode" | "LZW" | "BrotliDecode"
                            )
                        })
                        .unwrap_or(0);
                    let (pred_s, _, col_s, bpc_ps) = parametros_flate(dict_s, idx_s);
                    let col_s = col_s.unwrap_or(ancho_s);
                    // (v0.43) Igual que en la imagen: el BPC del
                    // diccionario de la máscara manda; el de
                    // DecodeParms solo vale para el ancho de fila del
                    // predictor y validado contra la longitud real.
                    let bpc_s = if pred_s != 1 {
                        match bpc_ps {
                            Some(bp) => {
                                let bytes_fila_s =
                                    ((col_s as u64 * bp as u64 + 7) / 8) as usize;
                                let por_fila_s =
                                    if (10..=15).contains(&pred_s) {
                                        bytes_fila_s + 1
                                    } else {
                                        bytes_fila_s
                                    };
                                if por_fila_s.saturating_mul(alto_s as usize)
                                    > muestras_s.len()
                                {
                                    bpc_s
                                } else {
                                    bp
                                }
                            }
                            None => bpc_s,
                        }
                    } else {
                        bpc_s
                    };
                    if let Ok(sin_s) =
                        deshacer_predictores(&muestras_s, col_s, alto_s, 1, bpc_s, pred_s)
                    {
                        let total_alfas = ancho_s as u64 * alto_s as u64;
                        if total_alfas <= 512 * 1024 * 1024 {
                            let (alfas_s, relleno_s) =
                                desempaquetar(&sin_s, bpc_s, total_alfas as usize);
                            if relleno_s {
                                rellenado_smask = true;
                            }
                            // /Decode de la máscara (v0.45): mapea la
                            // muestra a alfa; [1 0] invierte.
                            let decode_s =
                                dict_get(dict_s, b"Decode").map(numeros_array).unwrap_or_default();
                            let (d0, d1) = (
                                decode_s.first().copied().unwrap_or(0.0),
                                decode_s.get(1).copied().unwrap_or(1.0),
                            );
                            let alfa_de = |muestra: u8| -> u32 {
                                let a = d0 + (muestra as f32 / 255.0) * (d1 - d0);
                                (a.clamp(0.0, 1.0) * 255.0).round() as u32
                            };
                            // /Matte (v0.45): color contra el que los
                            // datos vienen pre-multiplicados (0-1 por
                            // componente; 1 valor = gris, 3 = RGB).
                            // Sin Matte los datos no están
                            // pre-multiplicados y se usa la mezcla
                            // normal.
                            let mate = dict_get(dict_s, b"Matte")
                                .map(numeros_array)
                                .filter(|v| !v.is_empty())
                                .map(|v| {
                                    let mut m = [0u32; 3];
                                    if v.len() == 1 {
                                        let g = (v[0].clamp(0.0, 1.0) * 255.0).round() as u32;
                                        m = [g, g, g];
                                    } else {
                                        for c in 0..3 {
                                            m[c] = (v
                                                .get(c)
                                                .copied()
                                                .unwrap_or(0.0)
                                                .clamp(0.0, 1.0)
                                                * 255.0)
                                                .round()
                                                as u32;
                                        }
                                    }
                                    m
                                });
                            // Escala del alfa al tamaño de la imagen
                            // (vecino más próximo) si la máscara trae
                            // otras dimensiones.
                            let misma_medida = ancho_s == ancho && alto_s == alto;
                            for y in 0..alto as usize {
                                for x in 0..ancho as usize {
                                    let i = y * ancho as usize + x;
                                    let muestra = if misma_medida {
                                        alfas_s.get(i).copied().unwrap_or(0)
                                    } else {
                                        let xs = (x * ancho_s as usize) / ancho as usize;
                                        let ys = (y * alto_s as usize) / alto as usize;
                                        alfas_s
                                            .get(ys * ancho_s as usize + xs)
                                            .copied()
                                            .unwrap_or(0)
                                    };
                                    let a = alfa_de(muestra);
                                    for c in 0..3 {
                                        let pos = i * 3 + c;
                                        if pos < rgb.len() {
                                            let v = rgb[pos] as u32;
                                            rgb[pos] = match mate {
                                                // Pre-multiplicado:
                                                // muestra = alfa·orig
                                                // + (1−alfa)·mate, y
                                                // el compuesto sobre
                                                // blanco es muestra +
                                                // (1−alfa)·(255−mate).
                                                Some(m) => (v
                                                    + (255 - a) * (255 - m[c]) / 255)
                                                    .min(255)
                                                    as u8,
                                                None => ((v * a + 255 * (255 - a)) / 255) as u8,
                                            };
                                        }
                                    }
                                }
                            }
                            aplicada = true;
                        }
                    }
                }
            }
        }
    }
    (aplicada, rellenado_smask)
}

/// Convierte las muestras crudas de una imagen a RGB de 8 bits.
/// `indice_predictor` es la posición en /Filter del filtro de
/// muestras (Flate, LZW o Brotli): sus DecodeParms traen el predictor
/// (v0.18; antes se buscaba solo FlateDecode).
/// Devuelve (rgb, rellenado): rellenado es true si faltaban datos y
/// se completó con ceros (v0.32, se avisa en el reporte).
pub(crate) fn muestras_a_rgb(
    doc: &Document,
    dict: &Dictionary,
    muestras: &[u8],
    ancho: u32,
    alto: u32,
    indice_predictor: usize,
) -> Result<(Vec<u8>, bool), String> {
    let bpc = dict_get(dict, b"BitsPerComponent")
        .and_then(|v| v.as_float().ok())
        .unwrap_or(8.0) as u32;
    if bpc != 1 && bpc != 2 && bpc != 4 && bpc != 8 && bpc != 16 {
        return Err(format!("BitsPerComponent {} no soportado", bpc));
    }
    let espacio = match dict.get(b"ColorSpace") {
        Ok(o) => espacio_muestras(doc, o)?,
        Err(_) => EspacioMuestras::Gris,
    };
    let componentes = componentes_de(&espacio);
    let (predictor, _colores_parm, columnas_parm, bpc_parm) =
        parametros_flate(dict, indice_predictor);
    // Sin DecodeParms, columnas = ancho de la imagen y bpc = el suyo.
    let columnas = columnas_parm.unwrap_or(ancho);
    // (v0.43, punto 5) El BPC del diccionario de la imagen manda;
    // el BitsPerComponent de DecodeParms solo vale para el ancho de
    // fila del predictor cuando Predictor != 1, y siempre validado:
    // Illustrator escribe BPC 4 en DecodeParms para imágenes de 8 bpc
    // (la longitud del stream lo prueba: 633x131x4 = 331.692 B) y con
    // 4 el predictor leía medias filas y el desempaquetado partía cada
    // byte en dos nibbles, lo que salía como rectángulo negro (la
    // SMask se componía con alfas basura). Si el ancho de fila que
    // implica el BPC de DecodeParms no cabe en los datos decodificados,
    // se ignora y se usa el del diccionario.
    let bpc_predictor = if predictor != 1 {
        match bpc_parm {
            Some(bp) => {
                let bytes_fila =
                    ((columnas as u64 * componentes as u64 * bp as u64 + 7) / 8) as usize;
                let por_fila = if (10..=15).contains(&predictor) {
                    bytes_fila + 1
                } else {
                    bytes_fila
                };
                if por_fila.saturating_mul(alto as usize) > muestras.len() {
                    bpc
                } else {
                    bp
                }
            }
            None => bpc,
        }
    } else {
        bpc
    };
    let sin_predictor = deshacer_predictores(
        muestras,
        columnas,
        alto,
        componentes,
        bpc_predictor,
        predictor,
    )?;
    // (v0.32) Aritmética comprobada y tope de 512 MB: ancho*alto en u32
    // se desborda con dimensiones declaradas gigantes.
    let total = ancho as u64 * alto as u64 * componentes as u64;
    if total > 512 * 1024 * 1024 {
        return Err("imagen demasiado grande (más de 512 MB de muestras)".to_string());
    }
    let total = total as usize;
    // (v0.43) El desempaquetado usa el BPC del diccionario de la
    // imagen, no el de DecodeParms (ver arriba): las muestras se
    // leen con el BPC real.
    let (valores, relleno) = desempaquetar(&sin_predictor, bpc, total);
    let total_rgb = ancho as u64 * alto as u64 * 3;
    if total_rgb > 512 * 1024 * 1024 {
        return Err("imagen demasiado grande (más de 512 MB de muestras)".to_string());
    }
    let mut rgb = Vec::with_capacity(total_rgb as usize);
    match &espacio {
        EspacioMuestras::Gris => {
            for v in valores {
                rgb.push(v);
                rgb.push(v);
                rgb.push(v);
            }
        }
        EspacioMuestras::Rgb => {
            rgb.extend_from_slice(&valores);
        }
        EspacioMuestras::Cmyk => {
            for px in valores.chunks(4) {
                if px.len() < 4 {
                    break;
                }
                let (c, m, y, k) = (px[0] as u32, px[1] as u32, px[2] as u32, px[3] as u32);
                rgb.push(((255 - c) * (255 - k) / 255) as u8);
                rgb.push(((255 - m) * (255 - k) / 255) as u8);
                rgb.push(((255 - y) * (255 - k) / 255) as u8);
            }
        }
        EspacioMuestras::Indexado { base, paleta } => {
            let comp_base = componentes_de(base);
            // (v0.43, punto 5) Cada entrada de la paleta se resuelve
            // por el espacio base: antes la base CMYK caía en el
            // brazo `_` y TODOS los índices salían (0,0,0) — el QR de
            // la boleta salía todo negro. Los índices se usan tal cual
            // (sin aplicar /Decode a los índices de paleta) y se
            // limitan a hival por el propio `paleta.get`.
            let hival = paleta.len() / comp_base.max(1) as usize;
            for idx in valores {
                let idx = (idx as usize).min(hival.saturating_sub(1));
                let inicio = idx * comp_base as usize;
                let entrada: Vec<u8> = (0..comp_base)
                    .map(|i| paleta.get(inicio + i as usize).copied().unwrap_or(0))
                    .collect();
                match base.as_ref() {
                    EspacioMuestras::Gris => {
                        let v = entrada.first().copied().unwrap_or(0);
                        rgb.push(v);
                        rgb.push(v);
                        rgb.push(v);
                    }
                    EspacioMuestras::Rgb => {
                        rgb.push(entrada.first().copied().unwrap_or(0));
                        rgb.push(entrada.get(1).copied().unwrap_or(0));
                        rgb.push(entrada.get(2).copied().unwrap_or(0));
                    }
                    EspacioMuestras::Cmyk => {
                        let comps: Vec<f32> = entrada
                            .iter()
                            .map(|v| *v as f32 / 255.0)
                            .collect();
                        let (r, g, b) =
                            componentes_muestras_a_rgb(base, &comps);
                        rgb.push(r);
                        rgb.push(g);
                        rgb.push(b);
                    }
                    _ => {
                        let comps: Vec<f32> = entrada
                            .iter()
                            .map(|v| *v as f32 / 255.0)
                            .collect();
                        let (r, g, b) =
                            componentes_muestras_a_rgb(base, &comps);
                        rgb.push(r);
                        rgb.push(g);
                        rgb.push(b);
                    }
                }
            }
        }
        // Lab, Separation y DeviceN (v0.17, Paquete D): las muestras
        // se mapean primero por /Decode a las unidades del espacio
        // (Lab: L 0-100, a/b en su rango; tintes: 0-1) y luego se
        // convierten a RGB (Lab con su punto blanco; los tintes con
        // su función, al espacio alternativo).
        EspacioMuestras::Lab {
            punto_blanco,
            rango,
        } => {
            let decode = dict_get(dict, b"Decode").map(numeros_array).unwrap_or_default();
            let dec = |i: usize, v: u8, defecto: (f32, f32)| -> f32 {
                let (d0, d1) = (
                    decode.get(2 * i).copied().unwrap_or(defecto.0),
                    decode.get(2 * i + 1).copied().unwrap_or(defecto.1),
                );
                d0 + (v as f32 / 255.0) * (d1 - d0)
            };
            for px in valores.chunks(3) {
                if px.len() < 3 {
                    break;
                }
                let l = dec(0, px[0], (0.0, 100.0));
                let a = dec(1, px[1], (rango[0], rango[1]));
                let b = dec(2, px[2], (rango[2], rango[3]));
                let (r, g, bb) = lab_a_rgb(l, a, b, *punto_blanco);
                rgb.push(r);
                rgb.push(g);
                rgb.push(bb);
            }
        }
        EspacioMuestras::Separacion { base, funcion } => {
            let decode = dict_get(dict, b"Decode").map(numeros_array).unwrap_or_default();
            for v in valores {
                let (d0, d1) = (
                    decode.first().copied().unwrap_or(0.0),
                    decode.get(1).copied().unwrap_or(1.0),
                );
                let tinte = d0 + (v as f32 / 255.0) * (d1 - d0);
                let comps = evaluar_funcion(funcion, &[tinte]);
                let (r, g, b) = componentes_muestras_a_rgb(base, &comps);
                rgb.push(r);
                rgb.push(g);
                rgb.push(b);
            }
        }
        EspacioMuestras::DeviceN { base, funcion, n } => {
            let decode = dict_get(dict, b"Decode").map(numeros_array).unwrap_or_default();
            for px in valores.chunks(*n) {
                if px.len() < *n {
                    break;
                }
                let tintes: Vec<f32> = px
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        let (d0, d1) = (
                            decode.get(2 * i).copied().unwrap_or(0.0),
                            decode.get(2 * i + 1).copied().unwrap_or(1.0),
                        );
                        d0 + (*v as f32 / 255.0) * (d1 - d0)
                    })
                    .collect();
                let comps = evaluar_funcion(funcion, &tintes);
                let (r, g, b) = componentes_muestras_a_rgb(base, &comps);
                rgb.push(r);
                rgb.push(g);
                rgb.push(b);
            }
        }
    }
    // Máscara de suavizado (SMask): compone sobre blanco.
    let (_aplicada_smask, rellenado_smask) =
        componer_smask_sobre_blanco(doc, dict, &mut rgb, ancho, alto);
    Ok((rgb, relleno || rellenado_smask))
}

/// Codifica píxeles RGB de 8 bits como PNG.
pub(crate) fn codificar_png(rgb: &[u8], ancho: u32, alto: u32) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut buf = Vec::new();
    let mut codificador = png::Encoder::new(&mut buf, ancho, alto);
    codificador.set_color(png::ColorType::Rgb);
    codificador.set_depth(png::BitDepth::Eight);
    let mut escritor = codificador.write_header()?;
    escritor.write_image_data(rgb)?;
    escritor.finish()?;
    Ok(buf)
}

/// Codifica píxeles RGBA de 8 bits como PNG (para las ImageMask:
/// lo que la plantilla no pinta es transparente, ver
/// `decodificar_mascara` en pdf_entrada_imagenes.rs).
pub(crate) fn codificar_png_rgba(
    rgba: &[u8],
    ancho: u32,
    alto: u32,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut buf = Vec::new();
    let mut codificador = png::Encoder::new(&mut buf, ancho, alto);
    codificador.set_color(png::ColorType::Rgba);
    codificador.set_depth(png::BitDepth::Eight);
    let mut escritor = codificador.write_header()?;
    escritor.write_image_data(rgba)?;
    escritor.finish()?;
    Ok(buf)
}

/// Bytes codificados de un flujo de imagen: el contenido tal cual,
/// quitando la envoltura ASCII85 si la cadena de filtros la trae
/// primero (los filtros se aplican en el orden del array, así que
/// ASCII85 es la capa exterior). Los decodificadores JPX/CCITT/JBIG2
/// reciben sus bytes sin esa envoltura.
/// Decodifica ASCII85 (cada 5 caracteres -> 4 bytes; 'z' = 4 ceros).
pub(crate) fn decodificar_ascii85(datos: &[u8]) -> Result<Vec<u8>, String> {
    let mut salida: Vec<u8> = Vec::new();
    let mut grupo: Vec<u8> = Vec::new();
    for &b in datos {
        if b == b'~' {
            break;
        }
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'z' && grupo.is_empty() {
            salida.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        if !(33..=117).contains(&b) {
            return Err("carácter ASCII85 inválido".to_string());
        }
        grupo.push(b - 33);
        if grupo.len() == 5 {
            let mut v: u32 = 0;
            for &d in &grupo {
                v = v * 85 + d as u32;
            }
            salida.extend_from_slice(&v.to_be_bytes());
            grupo.clear();
        }
    }
    if !grupo.is_empty() {
        let n = grupo.len();
        while grupo.len() < 5 {
            grupo.push(84); // 'u' (84) como relleno
        }
        let mut v: u32 = 0;
        for &d in &grupo {
            v = v * 85 + d as u32;
        }
        salida.extend_from_slice(&v.to_be_bytes()[..n - 1]);
    }
    Ok(salida)
}

/// DecodeParms del filtro en la posición `indice` de la cadena
/// (puede ser un diccionario único o un array paralelo a Filter).
pub(crate) fn parametros_de_filtro(dict: &Dictionary, indice: usize) -> Option<Dictionary> {
    let parms = match dict.get(b"DecodeParms") {
        Ok(Object::Array(arr)) => arr.get(indice).cloned(),
        Ok(o) => Some(o.clone()),
        Err(_) => None,
    }?;
    match parms {
        Object::Dictionary(d) => Some(d),
        _ => None,
    }
}

/// Decodifica JPEG 2000 a RGB (8 bits por componente). Devuelve
/// (rgb, ancho, alto). Las imágenes con submuestreo de croma o
/// espacios de color no convertibles dan error (se reportan como
/// imagen fallida, sin tumbar la conversión).
pub(crate) fn decodificar_jpx(datos: &[u8], nombre: &str) -> Result<(Vec<u8>, u32, u32), String> {
    let img = jpeg2k::Image::from_bytes(datos)
        .map_err(|e| format!("JPEG 2000 {}: no se pudo decodificar: {}", nombre, e))?;
    let pixeles = img
        .get_pixels(Some(255))
        .map_err(|e| format!("JPEG 2000 {}: no se pudo convertir a píxeles: {}", nombre, e))?;
    let (ancho, alto) = (pixeles.width, pixeles.height);
    if ancho == 0 || alto == 0 {
        return Err(format!("JPEG 2000 {}: dimensiones inválidas", nombre));
    }
    let rgb = match pixeles.data {
        jpeg2k::ImagePixelData::Rgb8(v) => v,
        jpeg2k::ImagePixelData::Rgba8(v) => {
            let mut rgb = Vec::with_capacity(v.len() / 4 * 3);
            for px in v.chunks_exact(4) {
                rgb.extend_from_slice(&px[..3]);
            }
            rgb
        }
        jpeg2k::ImagePixelData::L8(v) => {
            let mut rgb = Vec::with_capacity(v.len() * 3);
            for g in v {
                rgb.extend_from_slice(&[g, g, g]);
            }
            rgb
        }
        jpeg2k::ImagePixelData::La8(v) => {
            let mut rgb = Vec::with_capacity(v.len() / 2 * 3);
            for px in v.chunks_exact(2) {
                rgb.extend_from_slice(&[px[0], px[0], px[0]]);
            }
            rgb
        }
        jpeg2k::ImagePixelData::Rgb16(v) => v
            .iter()
            .map(|s| (s >> 8) as u8)
            .collect::<Vec<u8>>(),
        jpeg2k::ImagePixelData::Rgba16(v) => v
            .chunks_exact(4)
            .flat_map(|px| [(px[0] >> 8) as u8, (px[1] >> 8) as u8, (px[2] >> 8) as u8])
            .collect::<Vec<u8>>(),
        jpeg2k::ImagePixelData::L16(v) => {
            let mut rgb = Vec::with_capacity(v.len() * 3);
            for s in v {
                let g = (s >> 8) as u8;
                rgb.extend_from_slice(&[g, g, g]);
            }
            rgb
        }
        jpeg2k::ImagePixelData::La16(v) => {
            let mut rgb = Vec::with_capacity(v.len() / 2 * 3);
            for px in v.chunks_exact(2) {
                let g = (px[0] >> 8) as u8;
                rgb.extend_from_slice(&[g, g, g]);
            }
            rgb
        }
    };
    if rgb.len() != (ancho * alto * 3) as usize {
        return Err(format!(
            "JPEG 2000 {}: píxeles incompletos ({} bytes para {}×{})",
            nombre,
            rgb.len(),
            ancho,
            alto
        ));
    }
    Ok((rgb, ancho, alto))
}

/// Recolector de filas CCITT: cada fila llega como posiciones de
/// cambio de color (la fila empieza en blanco) y se expande a una
/// fila de grises (0 = negro, 255 = blanco).
pub(crate) struct RecolectorCcitt {
    columnas: u32,
    invertir: bool,
    filas: Vec<u8>,
}

impl hayro_ccitt::Decoder for RecolectorCcitt {
    fn push_row(&mut self, cambios: &[u32]) {
        let n = self.columnas as usize;
        let mut fila = vec![255u8; n];
        // Los cambios alternan: [negro..blanco, negro..blanco...].
        let mut i = 0;
        while i + 1 < cambios.len() {
            let a = cambios[i] as usize;
            let b = cambios[i + 1].min(self.columnas) as usize;
            for x in a.min(n)..b.min(n) {
                fila[x] = 0;
            }
            i += 2;
        }
        if cambios.len() % 2 == 1 {
            let a = cambios[cambios.len() - 1] as usize;
            for x in a.min(n)..n {
                fila[x] = 0;
            }
        }
        if self.invertir {
            for v in fila.iter_mut() {
                *v = 255 - *v;
            }
        }
        self.filas.extend_from_slice(&fila);
    }
}

/// Pela una cadena de filtros en orden de decodificación (v0.18):
/// el array /Filter ya viene en ese orden (primero ASCII85, luego
/// Flate, etc.). Los filtros de formato de imagen (DCT, JPX, CCITT,
/// JBIG2) no se pelan: producen los datos de imagen y los decodifica
/// su propio decodificador.
pub(crate) fn pelar_filtros(
    datos: &[u8],
    filtros: &[String],
    dict: &Dictionary,
) -> Result<Vec<u8>, String> {
    let mut datos = datos.to_vec();
    for (i, f) in filtros.iter().enumerate() {
        datos = match f.as_str() {
            "FlateDecode" | "Fl" => {
                descomprimir_zlib(&datos).map_err(|e| format!("FlateDecode: {}", e))?
            }
            "ASCII85Decode" | "A85" => {
                decodificar_ascii85(&datos).map_err(|e| format!("ASCII85Decode: {}", e))?
            }
            "ASCIIHexDecode" | "AHx" => {
                decodificar_ascii_hex(&datos).map_err(|e| format!("ASCIIHexDecode: {}", e))?
            }
            "RunLengthDecode" | "RL" => decodificar_run_length(&datos)
                .map_err(|e| format!("RunLengthDecode: {}", e))?,
            "LZWDecode" | "LZW" => {
                decodificar_lzw(&datos, dict, i).map_err(|e| format!("LZWDecode: {}", e))?
            }
            "BrotliDecode" => {
                decodificar_brotli(&datos).map_err(|e| format!("BrotliDecode: {}", e))?
            }
            otro => {
                return Err(format!(
                    "el filtro {} no se puede pelar (es de formato de imagen o no está soportado)",
                    otro
                ))
            }
        };
    }
    Ok(datos)
}

/// Decodifica una imagen CCITT (fax G3/G4) a RGB. Los parámetros
/// K/Columns/Rows/BlackIs1/EndOfLine/EncodedByteAlign/EndOfBlock se
/// leen del DecodeParms del filtro. K<0 es G4, K=0 es G3 1D y K>0 es
/// G3 2D. BlackIs1=true invierte la polaridad (en el PDF, por
/// defecto los bits 1 son blancos y hayro-ccitt entrega las filas
/// empezando en blanco, así que sin invertir ya sale bien).
pub(crate) fn decodificar_ccitt(
    datos: &[u8],
    dict: &Dictionary,
    ancho: u32,
    alto: u32,
    indice: usize,
) -> Result<(Vec<u8>, u32, u32), String> {
    let parms = parametros_de_filtro(dict, indice);
    let leer = |clave: &[u8], defecto: f32| -> f32 {
        parms
            .as_ref()
            .and_then(|d| d.get(clave).ok())
            .and_then(|v| v.as_float().ok())
            .unwrap_or(defecto)
    };
    // Los parámetros booleanos del PDF son objetos Boolean, no
    // números: as_float() no los lee, así que se prueban como bool.
    let leer_bool = |clave: &[u8], defecto: bool| -> bool {
        match parms.as_ref().and_then(|d| d.get(clave).ok()) {
            Some(v) => v
                .as_bool()
                .ok()
                .unwrap_or_else(|| v.as_float().map(|f| f != 0.0).unwrap_or(defecto)),
            None => defecto,
        }
    };
    let k = leer(b"K", 0.0) as i32;
    let columnas = leer(b"Columns", ancho as f32).max(1.0) as u32;
    let filas = leer(b"Rows", alto as f32).max(0.0) as u32;
    let black_is_1 = leer_bool(b"BlackIs1", false);
    let end_of_line = leer_bool(b"EndOfLine", false);
    let byte_align = leer_bool(b"EncodedByteAlign", false);
    let end_of_block = leer_bool(b"EndOfBlock", true);
    let encoding = if k < 0 {
        hayro_ccitt::EncodingMode::Group4
    } else if k == 0 {
        hayro_ccitt::EncodingMode::Group3_1D
    } else {
        hayro_ccitt::EncodingMode::Group3_2D
    };
    let ajustes = hayro_ccitt::DecodeSettings {
        columns: columnas,
        rows: filas,
        end_of_block,
        end_of_line,
        rows_are_byte_aligned: byte_align,
        encoding,
        strict: false,
    };
    let mut ctx = hayro_ccitt::DecoderContext::new(ajustes);
    let mut recolector = RecolectorCcitt {
        columnas,
        invertir: black_is_1,
        filas: Vec::new(),
    };
    hayro_ccitt::decode(datos, &mut recolector, &mut ctx)
        .map_err(|e| format!("CCITT: no se pudo decodificar: {}", e))?;
    let n_filas = (recolector.filas.len() / columnas.max(1) as usize) as u32;
    if n_filas == 0 {
        return Err("CCITT: no se decodificó ninguna fila".to_string());
    }
    // Recorta o completa a la altura declarada de la imagen.
    let mut grises = recolector.filas;
    let esperado = (columnas * alto) as usize;
    if grises.len() > esperado {
        grises.truncate(esperado);
    } else {
        grises.resize(esperado, 255);
    }
    let mut rgb = Vec::with_capacity(grises.len() * 3);
    for g in grises {
        rgb.extend_from_slice(&[g, g, g]);
    }
    Ok((rgb, columnas, alto))
}

/// Recolector de píxeles JBIG2: acumula la página en grises, una
/// fila por renglón (sin recortar: el ancho real se conoce al final,
/// desde la página decodificada).
pub(crate) struct RecolectorJbig2 {
    filas: Vec<Vec<u8>>,
    fila_actual: Vec<u8>,
}

impl hayro_jbig2::Decoder for RecolectorJbig2 {
    fn push_pixel(&mut self, negro: bool) {
        self.fila_actual.push(if negro { 0 } else { 255 });
    }

    fn push_pixel_chunk(&mut self, negro: bool, cantidad: u32) {
        let v = if negro { 0u8 } else { 255u8 };
        self.fila_actual
            .extend(std::iter::repeat(v).take((cantidad * 8) as usize));
    }

    fn next_line(&mut self) {
        let fila = std::mem::take(&mut self.fila_actual);
        self.filas.push(fila);
    }
}

/// Decodifica una imagen JBIG2 a RGB. El flujo del PDF suele llevar
/// los segmentos incrustados (sin cabecera de fichero); si trae la
/// cabecera (97 4A 42 32...) se usa el lector de fichero. Los
/// segmentos globales van en DecodeParms/JBIG2Globals.
pub(crate) fn decodificar_jbig2(
    doc: &Document,
    datos: &[u8],
    dict: &Dictionary,
    ancho: u32,
    alto: u32,
    indice: usize,
) -> Result<(Vec<u8>, u32, u32), String> {
    let ajustes = hayro_jbig2::DecodeSettings { strict: false };
    // Globales opcionales (otro flujo del PDF, referenciado).
    let mut globales: Option<hayro_jbig2::Globals> = None;
    if let Some(parms) = parametros_de_filtro(dict, indice) {
        if let Ok(Object::Reference(id)) = parms.get(b"JBIG2Globals") {
            if let Ok(obj) = doc.get_object(*id) {
                if let Ok(flujo) = obj.as_stream() {
                    let bytes = descomprimir_stream(flujo);
                    globales = hayro_jbig2::Globals::new(&bytes, &ajustes).ok();
                }
            }
        }
    }
    let es_fichero = datos.len() >= 8
        && datos[..8] == [0x97, 0x4A, 0x42, 0x32, 0x0D, 0x0A, 0x1A, 0x0A];
    let mut recolector = RecolectorJbig2 {
        filas: Vec::new(),
        fila_actual: Vec::new(),
    };
    let (ancho_pag, alto_pag) = if es_fichero {
        let fichero = hayro_jbig2::File::new(datos, &ajustes)
            .map_err(|e| format!("JBIG2: no se pudo leer el fichero: {}", e))?;
        let pagina = fichero
            .page(0)
            .ok_or_else(|| "JBIG2: el fichero no tiene páginas".to_string())?;
        let (w, h) = (pagina.width(), pagina.height());
        pagina
            .decode(&mut recolector)
            .map_err(|e| format!("JBIG2: no se pudo decodificar: {}", e))?;
        (w, h)
    } else {
        let pagina = hayro_jbig2::Page::new_embedded(datos, globales.as_ref(), &ajustes)
            .map_err(|e| format!("JBIG2: no se pudo leer los segmentos: {}", e))?;
        let (w, h) = (pagina.width(), pagina.height());
        pagina
            .decode(&mut recolector)
            .map_err(|e| format!("JBIG2: no se pudo decodificar: {}", e))?;
        (w, h)
    };
    if recolector.filas.is_empty() || ancho_pag == 0 || alto_pag == 0 {
        return Err("JBIG2: no se decodificó ninguna fila".to_string());
    }
    // Normaliza cada fila al ancho de la página decodificada (manda
    // sobre el declarado en el diccionario de la imagen).
    let mut grises: Vec<u8> = Vec::with_capacity((ancho_pag * alto_pag) as usize);
    for fila in recolector.filas.iter().take(alto_pag as usize) {
        let mut f = fila.clone();
        f.resize(ancho_pag as usize, 255);
        f.truncate(ancho_pag as usize);
        grises.extend_from_slice(&f);
    }
    grises.resize((ancho_pag * alto_pag) as usize, 255);
    let _ = (ancho, alto);
    let mut rgb = Vec::with_capacity(grises.len() * 3);
    for g in grises {
        rgb.extend_from_slice(&[g, g, g]);
    }
    Ok((rgb, ancho_pag, alto_pag))
}

/// Decodifica una imagen de un PDF a bytes listos para incrustar.
/// Devuelve (bytes, formato, aviso opcional: p. ej. transparencia perdida).
/// ¿Es un byte de blanco PDF? (v0.18, imágenes inline).
pub(crate) fn es_blanco_pdf(b: u8) -> bool {
    matches!(b, 0x00 | 0x09 | 0x0A | 0x0C | 0x0D | 0x20)
}

/// ¿Es un delimitador PDF? (v0.18, imágenes inline).
pub(crate) fn es_delimitador_pdf(b: u8) -> bool {
    matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

/// Expande una abreviatura de filtro o de espacio de color de una
/// imagen inline (Tabla 4.34-4.35 de la especificación).
pub(crate) fn expandir_abreviatura(nombre: &str) -> String {
    match nombre {
        "A85" => "ASCII85Decode",
        "AHx" => "ASCIIHexDecode",
        "Fl" => "FlateDecode",
        "LZW" => "LZWDecode",
        "RL" => "RunLengthDecode",
        "DCT" => "DCTDecode",
        "CCF" => "CCITTFaxDecode",
        "JPX" => "JPXDecode",
        "JBIG2" => "JBIG2Decode",
        "G" => "DeviceGray",
        "RGB" => "DeviceRGB",
        "CMYK" => "DeviceCMYK",
        "I" => "Indexed",
        otro => otro,
    }
    .to_string()
}

/// Convierte un token del diccionario de una imagen inline a objeto
/// lopdf, expandiendo las abreviaturas de filtros y espacios de color.
pub(crate) fn token_a_objeto(t: &Token) -> Object {
    match t {
        Token::Numero(n) => {
            if n.fract() == 0.0 && *n >= i32::MIN as f32 && *n <= i32::MAX as f32 {
                Object::Integer(*n as i64)
            } else {
                Object::Real(*n)
            }
        }
        Token::Nombre(n) => Object::Name(expandir_abreviatura(n).into_bytes()),
        Token::Palabra(p) => match p.as_str() {
            "true" => Object::Boolean(true),
            "false" => Object::Boolean(false),
            _ => Object::Name(expandir_abreviatura(p).into_bytes()),
        },
        Token::Cadena(b) => Object::String(b.clone(), lopdf::StringFormat::Literal),
        Token::Array(items) => Object::Array(items.iter().map(token_a_objeto).collect()),
        Token::Dict(entradas) => {
            let mut d = Dictionary::new();
            for (k, v) in entradas {
                d.set(k.as_bytes(), token_a_objeto(v));
            }
            Object::Dictionary(d)
        }
    }
}

/// Construye un diccionario lopdf desde las entradas de una imagen
/// inline, expandiendo las abreviaturas de sus claves (W/H/BPC/CS/
/// D/DP/F/IM) y de sus valores.
pub(crate) fn diccionario_inline(entradas: &[(String, Token)]) -> Dictionary {
    let mut dict = Dictionary::new();
    for (clave, valor) in entradas {
        let clave_larga = match clave.as_str() {
            "W" => "Width",
            "H" => "Height",
            "BPC" => "BitsPerComponent",
            "CS" => "ColorSpace",
            "D" => "Decode",
            "DP" => "DecodeParms",
            "F" => "Filter",
            "IM" => "ImageMask",
            otra => otra,
        };
        dict.set(clave_larga.as_bytes(), token_a_objeto(valor));
    }
    dict
}

/// Avanza el tokenizador hasta después del primer `EI` que siga a
/// un blanco (sin validar los datos): se usa cuando la imagen no se
/// va a decodificar (capa oculta o diccionario inválido).
pub(crate) fn saltar_hasta_ei(tok: &mut Tokenizador) {
    let datos = tok.datos();
    let len = datos.len();
    let mut i = tok.posicion();
    let mut destino = len;
    while i + 1 < len {
        if datos[i] == b'E' && datos[i + 1] == b'I' && i > 0 && es_blanco_pdf(datos[i - 1]) {
            destino = i + 2;
            break;
        }
        i += 1;
    }
    tok.establecer_posicion(destino);
}

/// Descomprime un stream: primero con lopdf (Flate/LZW) y, si no
/// puede, pelando su cadena de filtros con los decodificadores
/// propios (ASCII85, ASCIIHex, RunLength, Brotli, v0.18). Si tampoco
/// se puede, devuelve el contenido crudo (el comportamiento de
/// siempre: un stream sin filtro ya es su contenido).
pub(crate) fn descomprimir_stream(stream: &lopdf::Stream) -> Vec<u8> {
    match stream.decompressed_content() {
        Ok(c) => c,
        Err(_) => {
            let filtros = filtros_de(&stream.dict);
            pelar_filtros(&stream.content, &filtros, &stream.dict)
                .unwrap_or_else(|_| stream.content.clone())
        }
    }
}

#[cfg(test)]
mod pruebas_smask {
    use super::*;
    use lopdf::{Dictionary, Document, Object, Stream};

    /// Construye una SMask sintética sin filtro (muestras crudas) y
    /// devuelve (doc, dict_base) con la SMask referenciada.
    fn doc_con_smask(
        ancho_s: u32,
        alto_s: u32,
        muestras: Vec<u8>,
        extra_smask: &[(&[u8], Object)],
    ) -> (Document, Dictionary) {
        let mut doc = Document::new();
        let mut dict_s = Dictionary::new();
        dict_s.set(b"Width", Object::Integer(ancho_s as i64));
        dict_s.set(b"Height", Object::Integer(alto_s as i64));
        dict_s.set(b"BitsPerComponent", Object::Integer(8));
        dict_s.set(b"ColorSpace", Object::Name(b"DeviceGray".to_vec()));
        for (k, v) in extra_smask {
            dict_s.set(*k, v.clone());
        }
        let id = doc.add_object(Object::Stream(Stream::new(dict_s, muestras)));
        let mut dict = Dictionary::new();
        dict.set(b"SMask", Object::Reference(id));
        (doc, dict)
    }

    #[test]
    fn smask_sin_matte_mezcla_normal() {
        // Sin /Matte los datos no están pre-multiplicados: la mezcla
        // de siempre (muestra·alfa + 255·(1−alfa)).
        let (doc, dict) = doc_con_smask(1, 1, vec![128], &[]);
        let mut rgb = vec![200u8, 100, 50];
        let (aplicada, _) = componer_smask_sobre_blanco(&doc, &dict, &mut rgb, 1, 1);
        assert!(aplicada);
        assert_eq!(rgb, vec![227, 177, 152]);
    }

    #[test]
    fn smask_matte_negro_no_duplica_alfa() {
        // (v0.45) Con /Matte [0 0 0] la muestra ya viene
        // pre-multiplicada (muestra = alfa·orig): el compuesto es
        // muestra + 255·(1−alfa), sin multiplicar por el alfa otra
        // vez. Con alfa 128 y muestra 200 el resultado es 255
        // (200+127), no 227 como daría la mezcla normal.
        let mate = Object::Array(vec![Object::Real(0.0), Object::Real(0.0), Object::Real(0.0)]);
        let (doc, dict) = doc_con_smask(1, 1, vec![128], &[(b"Matte", mate)]);
        let mut rgb = vec![200u8, 100, 50];
        let (aplicada, _) = componer_smask_sobre_blanco(&doc, &dict, &mut rgb, 1, 1);
        assert!(aplicada);
        assert_eq!(rgb, vec![255, 227, 177]);
    }

    #[test]
    fn smask_matte_blanco_no_cambia_nada() {
        // Con mate blanco el compuesto es la muestra tal cual
        // (muestra + (1−alfa)·0), sea cual sea el alfa.
        let mate = Object::Array(vec![Object::Real(1.0), Object::Real(1.0), Object::Real(1.0)]);
        let (doc, dict) = doc_con_smask(1, 1, vec![128], &[(b"Matte", mate)]);
        let mut rgb = vec![200u8, 100, 50];
        let (aplicada, _) = componer_smask_sobre_blanco(&doc, &dict, &mut rgb, 1, 1);
        assert!(aplicada);
        assert_eq!(rgb, vec![200, 100, 50]);
    }

    #[test]
    fn smask_decode_invertido() {
        // /Decode [1 0]: la muestra 0 es opaca y la 255
        // transparente (al revés que por defecto).
        let decode =
            Object::Array(vec![Object::Real(1.0), Object::Real(0.0)]);
        let (doc, dict) = doc_con_smask(2, 1, vec![0, 255], &[(b"Decode", decode)]);
        let mut rgb = vec![200u8, 100, 50, 10, 20, 30];
        let (aplicada, _) = componer_smask_sobre_blanco(&doc, &dict, &mut rgb, 2, 1);
        assert!(aplicada);
        assert_eq!(rgb, vec![200, 100, 50, 255, 255, 255]);
    }

    #[test]
    fn smask_mas_pequena_se_escala() {
        // (v0.45) Máscara de 2×1 sobre imagen de 4×2: el alfa se
        // escala por vecino más próximo (cada muestra cubre un
        // bloque de 2×2); antes se leía con las dimensiones de la
        // imagen y el alfa quedaba desalineado.
        let (doc, dict) = doc_con_smask(2, 1, vec![0, 255], &[]);
        let mut rgb = Vec::new();
        for _ in 0..8 {
            rgb.extend_from_slice(&[100u8, 150, 200]);
        }
        let (aplicada, _) = componer_smask_sobre_blanco(&doc, &dict, &mut rgb, 4, 2);
        assert!(aplicada);
        assert_eq!(
            rgb,
            vec![
                255, 255, 255, 255, 255, 255, 100, 150, 200, 100, 150, 200, //
                255, 255, 255, 255, 255, 255, 100, 150, 200, 100, 150, 200,
            ]
        );
    }
}
