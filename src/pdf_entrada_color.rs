//! Pdf entrada color (v0.41, punto 5).
//!
//! Código movido sin cambios desde src/pdf_entrada.rs; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use lopdf::{Dictionary, Document, Object};
use std::collections::HashMap;
use crate::pdf_reparacion::{dict_get, nombre_a_str, resolver};
use crate::pdf_entrada_texto::{Token, Tokenizador};
use crate::pdf_entrada_filtros::descomprimir_stream;

/// Componentes de color de un array de números del PDF.
pub(crate) fn numeros_array(obj: &Object) -> Vec<f32> {
    match obj {
        Object::Array(arr) => arr.iter().filter_map(|v| v.as_float().ok()).collect(),
        _ => Vec::new(),
    }
}

/// CMYK → RGB calibrado (v0.35): la fórmula ingenua (1-C)(1-K) pinta
/// los azules CMYK demasiado vivos (la banda del Cosmos salía #0048E0
/// cuando el PDF se ve #1C4F9C). Se calibró contra el render de
/// referencia (poppler, gestión de color ICC): 500 muestras CMYK en
/// rejilla, ajuste lineal por canal sobre el residuo respecto a la
/// fórmula ingenua, sin término independiente para que el blanco
/// (0,0,0,0) siga siendo exactamente (255,255,255) — si no, los
/// rectángulos blancos dejarían de detectarse como blancos. Error medio
/// absoluto ≈ 2.4/4.1/4.7 sobre 255; la banda del Cosmos
/// (1, 0.68, 0, 0.12) sale (25, 72, 160) frente al real (28, 79, 156).
pub(crate) fn cmyk_a_rgb_f32(c: f32, m: f32, y: f32, k: f32) -> (f32, f32, f32) {
    let (c, m, y, k) = (
        c.clamp(0.0, 1.0),
        m.clamp(0.0, 1.0),
        y.clamp(0.0, 1.0),
        k.clamp(0.0, 1.0),
    );
    let (nr, ng, nb) = (
        (1.0 - c) * (1.0 - k),
        (1.0 - m) * (1.0 - k),
        (1.0 - y) * (1.0 - k),
    );
    // Características: C, M, Y, K, CK, MK, YK, CM, CY, MY.
    let f = [c, m, y, k, c * k, m * k, y * k, c * m, c * y, m * y];
    // Coeficientes del residuo por canal (R, G, B).
    let cr = [
        0.0352, -0.0355, -0.0380, 0.1825, -0.2561, -0.0471, -0.0017, 0.1448, 0.0356,
        0.0325,
    ];
    let cg = [
        -0.2618, 0.1053, -0.0877, 0.2006, 0.0849, -0.3912, 0.0261, 0.2752, 0.0378,
        0.1023,
    ];
    let cb = [
        -0.0107, -0.3759, 0.0840, 0.2365, -0.0797, 0.1199, -0.4105, -0.0238, 0.1831,
        0.3624,
    ];
    let prod = |coef: &[f32; 10]| -> f32 {
        f.iter().zip(coef.iter()).map(|(a, b)| a * b).sum()
    };
    (
        (nr + prod(&cr)).clamp(0.0, 1.0),
        (ng + prod(&cg)).clamp(0.0, 1.0),
        (nb + prod(&cb)).clamp(0.0, 1.0),
    )
}

/// CMYK → RGB 0-255 con la calibración de `cmyk_a_rgb_f32`.
pub(crate) fn cmyk_a_rgb_u8(c: f32, m: f32, y: f32, k: f32) -> (u8, u8, u8) {
    let (r, g, b) = cmyk_a_rgb_f32(c, m, y, k);
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    (q(r), q(g), q(b))
}

/// Convierte componentes de color a RGB 0-255 según el espacio.
pub(crate) fn componentes_a_rgb(vals: &[f32], espacio: &str) -> (u8, u8, u8) {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    match espacio {
        "DeviceGray" => {
            let g = b(vals.first().copied().unwrap_or(0.0));
            (g, g, g)
        }
        "DeviceCMYK" => {
            let (c, m, y, k) = (
                vals.first().copied().unwrap_or(0.0),
                vals.get(1).copied().unwrap_or(0.0),
                vals.get(2).copied().unwrap_or(0.0),
                vals.get(3).copied().unwrap_or(0.0),
            );
            cmyk_a_rgb_u8(c, m, y, k)
        }
        _ => (
            b(vals.first().copied().unwrap_or(0.0)),
            b(vals.get(1).copied().unwrap_or(0.0)),
            b(vals.get(2).copied().unwrap_or(0.0)),
        ),
    }
}

/// Color del punto medio de una función de sombreado (el dominante
/// del degradado). Tipo 2 (exponencial): punto medio de C0 y C1.
/// Tipo 3 (costura): el punto medio de la sub-función central.
/// Tipo 0 (muestreada, 1D): la muestra central.
pub(crate) fn color_medio_funcion(
    doc: &Document,
    obj: &Object,
    espacio: &str,
) -> Option<(u8, u8, u8)> {
    let res = resolver(doc, obj)?;
    let dict = res.as_dict().ok()?;
    let tipo = dict_get(dict, b"FunctionType")
        .and_then(|v| v.as_i64().ok())
        .unwrap_or(-1);
    match tipo {
        2 => {
            let c0 = dict_get(dict, b"C0").map(numeros_array).unwrap_or_default();
            let c1 = dict_get(dict, b"C1").map(numeros_array).unwrap_or_default();
            if c0.is_empty() || c1.is_empty() {
                return None;
            }
            let medio: Vec<f32> = c0
                .iter()
                .zip(c1.iter())
                .map(|(a, b)| (a + b) / 2.0)
                .collect();
            Some(componentes_a_rgb(&medio, espacio))
        }
        3 => {
            let funciones = dict_get(dict, b"Functions")
                .and_then(|f| resolver(doc, f))
                .and_then(|f| f.as_array().ok())?;
            if funciones.is_empty() {
                return None;
            }
            let medio = &funciones[funciones.len() / 2];
            color_medio_funcion(doc, medio, espacio)
        }
        0 => {
            // Muestreada: toma la muestra central de la primera dimensión.
            let size = dict_get(dict, b"Size").map(numeros_array).unwrap_or_default();
            let n = size.first().copied().unwrap_or(0.0) as usize;
            if n == 0 {
                return None;
            }
            let bits = dict_get(dict, b"BitsPerSample")
                .and_then(|v| v.as_i64().ok())
                .unwrap_or(8) as usize;
            if bits == 0 || bits > 16 {
                return None;
            }
            let rango = dict_get(dict, b"Range").map(numeros_array).unwrap_or_default();
            let decode = dict_get(dict, b"Decode").map(numeros_array).unwrap_or_default();
            let ncomp = rango.len() / 2;
            if ncomp == 0 {
                return None;
            }
            let datos: Vec<u8> = match dict_get(dict, b"DataSource") {
                Some(ds) => match resolver(doc, ds) {
                    Some(Object::Stream(s)) => s.content.clone(),
                    Some(Object::Array(arr)) => arr
                        .iter()
                        .filter_map(|v| v.as_i64().ok().map(|i| i as u8))
                        .collect(),
                    _ => return None,
                },
                None => return None,
            };
            let idx = n / 2;
            let leer_muestra = |i: usize| -> f32 {
                // Lee el bit i-ésimo (MSB primero) de `bits` bits.
                let mut v: u32 = 0;
                for k in 0..bits {
                    let bit = i * bits + k;
                    let byte = datos.get(bit / 8).copied().unwrap_or(0);
                    let b = (byte >> (7 - (bit % 8))) & 1;
                    v = (v << 1) | b as u32;
                }
                v as f32 / ((1u32 << bits) - 1) as f32
            };
            let mut comps: Vec<f32> = Vec::new();
            for c in 0..ncomp {
                let crudo = leer_muestra(idx * ncomp + c);
                let (d0, d1) = (
                    decode.get(2 * c).copied().unwrap_or(0.0),
                    decode.get(2 * c + 1).copied().unwrap_or(1.0),
                );
                let (r0, r1) = (
                    rango.get(2 * c).copied().unwrap_or(0.0),
                    rango.get(2 * c + 1).copied().unwrap_or(1.0),
                );
                // Decodifica a rango y luego a 0-1 por el rango.
                let val = d0 + crudo * (d1 - d0);
                let norm = if (r1 - r0).abs() > 1e-6 {
                    (val - r0) / (r1 - r0)
                } else {
                    val
                };
                comps.push(norm);
            }
            Some(componentes_a_rgb(&comps, espacio))
        }
        _ => None,
    }
}

/// Lector de bits, el bit más significativo primero, sobre el
/// stream de un sombreado Gouraud/Coons (tipos 4-7).
pub(crate) struct LectorBits<'a> {
    datos: &'a [u8],
    pos: usize,
}

impl<'a> LectorBits<'a> {
    fn new(datos: &'a [u8]) -> Self {
        Self { datos, pos: 0 }
    }

    fn leer(&mut self, nbits: usize) -> Option<u32> {
        if nbits == 0 || nbits > 32 {
            return None;
        }
        let mut v: u32 = 0;
        for _ in 0..nbits {
            let byte = *self.datos.get(self.pos / 8)?;
            let b = (byte >> (7 - (self.pos % 8))) & 1;
            v = (v << 1) | b as u32;
            self.pos += 1;
        }
        Some(v)
    }

    fn quedan(&self) -> usize {
        self.datos.len() * 8 - self.pos
    }
}

/// Color dominante de un sombreado Gouraud/Coons (ShadingType 4-7,
/// v0.17, Paquete D): el promedio de los colores de sus vértices (en
/// los parches 6 y 7 solo las esquinas llevan color). Los vértices se
/// muestrean con un tope (20.000) para que un sombreado enorme no
/// cueste tiempo. `datos` es el stream del sombreado ya descomprimido.
pub(crate) fn color_dominante_gouraud(
    doc: &Document,
    dict: &Dictionary,
    datos: &[u8],
) -> Option<(u8, u8, u8)> {
    let tipo = dict_get(dict, b"ShadingType")
        .and_then(|v| v.as_i64().ok())
        .unwrap_or(-1);
    if !(4..=7).contains(&tipo) {
        return None;
    }
    let bpc_coord = dict_get(dict, b"BitsPerCoordinate")
        .and_then(|v| v.as_i64().ok())
        .unwrap_or(8) as usize;
    let bpc_comp = dict_get(dict, b"BitsPerComponent")
        .and_then(|v| v.as_i64().ok())
        .unwrap_or(8) as usize;
    let bpc_flag = dict_get(dict, b"BitsPerFlag")
        .and_then(|v| v.as_i64().ok())
        .unwrap_or(2) as usize;
    if bpc_coord == 0 || bpc_coord > 32 || bpc_comp == 0 || bpc_comp > 16 || bpc_flag > 8 {
        return None;
    }
    let decode = dict_get(dict, b"Decode").map(numeros_array).unwrap_or_default();
    let espacio = match dict_get(dict, b"ColorSpace") {
        Some(cs) => match resolver(doc, cs) {
            Some(r) => resolver_espacio_color(doc, &r),
            None => EspacioColorResuelto::Otro,
        },
        None => EspacioColorResuelto::Otro,
    };
    let ncomp = match &espacio {
        EspacioColorResuelto::Gris | EspacioColorResuelto::Separacion { .. } => 1,
        EspacioColorResuelto::Rgb | EspacioColorResuelto::Lab { .. } => 3,
        EspacioColorResuelto::Cmyk => 4,
        EspacioColorResuelto::DeviceN { n, .. } => *n,
        EspacioColorResuelto::Otro => 3,
    };
    // Decode: [xmin xmax ymin ymax c0min c0max ...]; el componente c
    // de color es la entrada 2+c.
    let dec = |i: usize, crudo: u32, bits: usize| -> f32 {
        let max = ((1u32 << bits) - 1) as f32;
        let norm = crudo as f32 / max;
        let (d0, d1) = (
            decode.get(2 * i).copied().unwrap_or(0.0),
            decode.get(2 * i + 1).copied().unwrap_or(1.0),
        );
        d0 + norm * (d1 - d0)
    };
    let mut lector = LectorBits::new(datos);
    let mut suma = vec![0.0f64; ncomp];
    let mut n = 0usize;
    const MAX_VERTICES: usize = 20_000;
    // Esquinas que llevan color en cada parche (índice 0-based del
    // punto): Coons (6): 0, 3, 6, 9; tensor-product (7): 0, 3, 12, 15.
    let esquinas: &[usize] = match tipo {
        6 => &[0, 3, 6, 9],
        7 => &[0, 3, 12, 15],
        _ => &[],
    };
    match tipo {
        4 => {
            // Vértice libre: flag + x + y + color en cada vértice.
            while n < MAX_VERTICES {
                if lector.quedan() < bpc_flag + 2 * bpc_coord + ncomp * bpc_comp {
                    break;
                }
                let _flag = lector.leer(bpc_flag)?;
                let _x = lector.leer(bpc_coord)?;
                let _y = lector.leer(bpc_coord)?;
                for c in 0..ncomp {
                    let crudo = lector.leer(bpc_comp)?;
                    suma[c] += dec(2 + c, crudo, bpc_comp) as f64;
                }
                n += 1;
            }
        }
        5 => {
            // Malla (lattice): sin flag; todos los vértices llevan
            // color. Sin /VerticesPerRow el sombreado está malformado.
            let por_fila = dict_get(dict, b"VerticesPerRow")
                .and_then(|v| v.as_i64().ok())
                .unwrap_or(0);
            if por_fila <= 0 {
                return None;
            }
            while n < MAX_VERTICES {
                if lector.quedan() < 2 * bpc_coord + ncomp * bpc_comp {
                    break;
                }
                let _x = lector.leer(bpc_coord)?;
                let _y = lector.leer(bpc_coord)?;
                for c in 0..ncomp {
                    let crudo = lector.leer(bpc_comp)?;
                    suma[c] += dec(2 + c, crudo, bpc_comp) as f64;
                }
                n += 1;
            }
        }
        6 | 7 => {
            let puntos = if tipo == 6 { 12 } else { 16 };
            while n < MAX_VERTICES {
                if lector.quedan() < bpc_flag {
                    break;
                }
                let _flag = lector.leer(bpc_flag)?;
                for p in 0..puntos {
                    if lector.quedan() < 2 * bpc_coord {
                        break;
                    }
                    let _x = lector.leer(bpc_coord)?;
                    let _y = lector.leer(bpc_coord)?;
                    if esquinas.contains(&p) {
                        if lector.quedan() < ncomp * bpc_comp {
                            break;
                        }
                        for c in 0..ncomp {
                            let crudo = lector.leer(bpc_comp)?;
                            suma[c] += dec(2 + c, crudo, bpc_comp) as f64;
                        }
                        n += 1;
                    }
                }
            }
        }
        _ => return None,
    }
    if n == 0 {
        return None;
    }
    let medio: Vec<f32> = suma.iter().map(|s| (s / n as f64) as f32).collect();
    Some(componentes_espacio_a_rgb(&espacio, &medio))
}

/// Color dominante de un patrón de mosaico (PatternType 1, v0.17,
/// Paquete D): el primer color de relleno que pinta su contenido
/// (`rg`, `k`, `g` o `sc`/`scn` con el espacio de sus recursos).
/// Un mosaico sin color de relleno no tiene dominante.
pub(crate) fn color_dominante_tiling(doc: &Document, obj: &Object) -> Option<(u8, u8, u8)> {
    let stream = obj.as_stream().ok()?;
    let dict = &stream.dict;
    let contenido = descomprimir_stream(stream);
    // Espacios de color de los recursos del mosaico.
    let mut espacios: HashMap<String, EspacioColorResuelto> = HashMap::new();
    if let Some(obj_rec) = dict_get(dict, b"Resources") {
        if let Some(res_rec) = resolver(doc, obj_rec) {
            if let Ok(dict_rec) = res_rec.as_dict() {
                if let Some(obj_cs) = dict_get(dict_rec, b"ColorSpace") {
                    if let Some(res_cs) = resolver(doc, obj_cs) {
                        if let Ok(dict_cs) = res_cs.as_dict() {
                            for (nombre, obj_c) in dict_cs.iter() {
                                let nombre =
                                    String::from_utf8_lossy(nombre).into_owned();
                                if let Some(res_c) = resolver(doc, obj_c) {
                                    espacios.insert(
                                        nombre,
                                        resolver_espacio_color(doc, &res_c),
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // Se tokeniza el contenido del mosaico y se toma el primer color.
    let mut tok = Tokenizador::nuevo(&contenido);
    let mut pila: Vec<Token> = Vec::new();
    let mut espacio = EspacioColorResuelto::Rgb;
    while let Some(t) = tok.siguiente() {
        match t {
            Token::Palabra(op) => {
                let nums: Vec<f32> = pila
                    .iter()
                    .filter_map(|t| {
                        if let Token::Numero(v) = t {
                            Some(*v)
                        } else {
                            None
                        }
                    })
                    .collect();
                let nombre = pila.iter().find_map(|t| {
                    if let Token::Nombre(n) = t {
                        Some(n.clone())
                    } else {
                        None
                    }
                });
                let color = match op.as_str() {
                    "rg" | "RG" if nums.len() >= 3 => Some((
                        (nums[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                        (nums[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                        (nums[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                    )),
                    "k" | "K" if nums.len() >= 4 => {
                        let (c, m, y, k) = (nums[0], nums[1], nums[2], nums[3]);
                        Some(cmyk_a_rgb_u8(c, m, y, k))
                    }
                    "g" | "G" if !nums.is_empty() => {
                        let g = (nums[0].clamp(0.0, 1.0) * 255.0).round() as u8;
                        Some((g, g, g))
                    }
                    "cs" | "CS" => {
                        if let Some(n) = nombre {
                            espacio = espacios
                                .get(&n)
                                .cloned()
                                .unwrap_or_else(|| match n.as_str() {
                                    "DeviceRGB" | "CalRGB" => EspacioColorResuelto::Rgb,
                                    "DeviceGray" | "CalGray" => {
                                        EspacioColorResuelto::Gris
                                    }
                                    "DeviceCMYK" => EspacioColorResuelto::Cmyk,
                                    _ => EspacioColorResuelto::Otro,
                                });
                        }
                        None
                    }
                    "sc" | "SC" | "scn" | "SCN" => {
                        color_desde_sc(&espacio, &nums).map(|(r, g, b)| {
                            (
                                (r.clamp(0.0, 1.0) * 255.0).round() as u8,
                                (g.clamp(0.0, 1.0) * 255.0).round() as u8,
                                (b.clamp(0.0, 1.0) * 255.0).round() as u8,
                            )
                        })
                    }
                    _ => None,
                };
                if let Some(c) = color {
                    return Some(c);
                }
                pila.clear();
            }
            Token::Numero(_) | Token::Nombre(_) => pila.push(t),
            _ => {}
        }
    }
    None
}

/// Color dominante de un sombreado: tipos 2 y 3 (axial/radial) por el
/// punto medio de su función; tipos 4-7 (Gouraud/Coons, v0.17,
/// Paquete D) por el promedio de los colores de sus vértices. Los
/// tipos 4-7 son streams: su color sale de los datos del stream.
pub(crate) fn color_dominante_shading(doc: &Document, obj: &Object) -> Option<(u8, u8, u8)> {
    // El sombreado puede ser un diccionario (tipos 2 y 3) o un stream
    // (tipos 4-7): as_dict() falla para streams, así que se toma el
    // dict del stream cuando hace falta.
    let dict = match obj.as_dict() {
        Ok(d) => d,
        Err(_) => obj.as_stream().ok().map(|s| &s.dict)?,
    };
    let tipo = dict_get(dict, b"ShadingType")
        .and_then(|v| v.as_i64().ok())
        .unwrap_or(-1);
    if (4..=7).contains(&tipo) {
        let stream = obj.as_stream().ok()?;
        let datos = descomprimir_stream(stream);
        return color_dominante_gouraud(doc, dict, &datos);
    }
    if tipo != 2 && tipo != 3 {
        return None;
    }
    let espacio = match dict_get(dict, b"ColorSpace") {
        Some(cs) => match resolver(doc, cs) {
            Some(Object::Name(n)) => String::from_utf8_lossy(n).into_owned(),
            Some(Object::Array(arr)) => arr
                .first()
                .and_then(|v| v.as_name().ok())
                .map(|n| String::from_utf8_lossy(n).into_owned())
                .unwrap_or_default(),
            _ => String::new(),
        },
        None => String::new(),
    };
    let funcion = dict_get(dict, b"Function")?;
    color_medio_funcion(doc, funcion, &espacio)
}

/// True si el diccionario de sombreado es Gouraud/Coons (tipos 4-7):
/// su color dominante es una aproximación, y se avisa en el reporte.
pub(crate) fn es_sombreado_gouraud(dict: &Dictionary) -> bool {
    let tipo = dict_get(dict, b"ShadingType")
        .and_then(|v| v.as_i64().ok())
        .unwrap_or(-1);
    (4..=7).contains(&tipo)
}

// ---- movido desde src/pdf_entrada.rs (v0.41, punto 5) ----
/// Una función de PDF resuelta para evaluarla por puntos: la
/// transformación de tinte de un color Separation/DeviceN, o la
/// función de un degradado. Tipos 0 (muestreada), 2 (exponencial) y
/// 3 (cosida); el tipo 4 (calculadora PostScript) no se soporta.
#[derive(Debug, Clone)]
pub(crate) enum FuncionTinte {
    Exponencial {
        dominio: (f32, f32),
        c0: Vec<f32>,
        c1: Vec<f32>,
        n: f32,
        rango: Vec<f32>,
    },
    Muestreada {
        dominio: Vec<f32>,
        rango: Vec<f32>,
        size: Vec<usize>,
        bpc: u32,
        encode: Vec<f32>,
        decode: Vec<f32>,
        muestras: Vec<u8>,
    },
    Cosida {
        dominio: (f32, f32),
        bounds: Vec<f32>,
        encode: Vec<f32>,
        funciones: Vec<FuncionTinte>,
    },
}

/// Lee una función de PDF (dict o stream) y la resuelve para
/// evaluarla. Devuelve Err si es de tipo 4 (PostScript) o no se puede
/// leer.
pub(crate) fn leer_funcion(doc: &Document, obj: &Object) -> Result<FuncionTinte, String> {
    let res = resolver(doc, obj).ok_or_else(|| "función no resoluble".to_string())?;
    // Tipo 0: la función ES un stream (sus datos son el contenido).
    let (dict, datos_stream): (&Dictionary, Option<Vec<u8>>) = match &res {
        Object::Stream(s) => (
            &s.dict,
            Some(
                descomprimir_stream(s),
            ),
        ),
        _ => (
            res.as_dict()
                .map_err(|_| "la función no es un diccionario".to_string())?,
            None,
        ),
    };
    let tipo = dict_get(dict, b"FunctionType")
        .and_then(|v| v.as_i64().ok())
        .unwrap_or(-1);
    match tipo {
        2 => {
            let dominio = dict_get(dict, b"Domain").map(numeros_array).unwrap_or_default();
            let dominio = (
                dominio.first().copied().unwrap_or(0.0),
                dominio.get(1).copied().unwrap_or(1.0),
            );
            let c0 = dict_get(dict, b"C0").map(numeros_array).unwrap_or_default();
            let c1 = dict_get(dict, b"C1").map(numeros_array).unwrap_or_default();
            let n = dict_get(dict, b"N")
                .and_then(|v| v.as_float().ok())
                .unwrap_or(1.0);
            let rango = dict_get(dict, b"Range").map(numeros_array).unwrap_or_default();
            if c0.is_empty() || c1.is_empty() {
                return Err("función exponencial sin C0/C1".to_string());
            }
            Ok(FuncionTinte::Exponencial {
                dominio,
                c0,
                c1,
                n,
                rango,
            })
        }
        0 => {
            let dominio = dict_get(dict, b"Domain").map(numeros_array).unwrap_or_default();
            let rango = dict_get(dict, b"Range").map(numeros_array).unwrap_or_default();
            let size_f = dict_get(dict, b"Size").map(numeros_array).unwrap_or_default();
            let size: Vec<usize> = size_f.iter().map(|v| *v as usize).collect();
            let bpc = dict_get(dict, b"BitsPerSample")
                .and_then(|v| v.as_i64().ok())
                .unwrap_or(8) as u32;
            if size.is_empty() || size.iter().any(|s| *s == 0) {
                return Err("función muestreada sin /Size".to_string());
            }
            if ![1, 2, 4, 8, 16].contains(&bpc) {
                return Err(format!(
                    "BitsPerSample {} no soportado en función",
                    bpc
                ));
            }
            let encode = dict_get(dict, b"Encode").map(numeros_array).unwrap_or_default();
            let encode = if encode.len() == 2 * size.len() {
                encode
            } else {
                // Por defecto: [0 s0-1 0 s1-1 ...].
                let mut e = Vec::new();
                for s in &size {
                    e.push(0.0);
                    e.push((*s as f32) - 1.0);
                }
                e
            };
            let decode = dict_get(dict, b"Decode").map(numeros_array).unwrap_or_default();
            let decode = if decode.is_empty() {
                rango.clone()
            } else {
                decode
            };
            let muestras = match datos_stream {
                Some(d) => d,
                None => match dict_get(dict, b"DataSource") {
                    Some(ds) => match resolver(doc, ds) {
                        Some(Object::Stream(s)) => descomprimir_stream(s),
                        Some(Object::Array(arr)) => arr
                            .iter()
                            .filter_map(|v| v.as_i64().ok().map(|i| i as u8))
                            .collect(),
                        _ => return Err("función muestreada sin datos".to_string()),
                    },
                    None => return Err("función muestreada sin datos".to_string()),
                },
            };
            Ok(FuncionTinte::Muestreada {
                dominio,
                rango,
                size,
                bpc,
                encode,
                decode,
                muestras,
            })
        }
        3 => {
            let funciones_obj = dict_get(dict, b"Functions")
                .and_then(|f| resolver(doc, f))
                .and_then(|f| f.as_array().ok())
                .ok_or_else(|| "función cosida sin /Functions".to_string())?;
            let mut funciones = Vec::new();
            for f in funciones_obj {
                funciones.push(leer_funcion(doc, f)?);
            }
            if funciones.is_empty() {
                return Err("función cosida vacía".to_string());
            }
            let dominio = dict_get(dict, b"Domain").map(numeros_array).unwrap_or_default();
            let dominio = (
                dominio.first().copied().unwrap_or(0.0),
                dominio.get(1).copied().unwrap_or(1.0),
            );
            let bounds = dict_get(dict, b"Bounds").map(numeros_array).unwrap_or_default();
            let encode = dict_get(dict, b"Encode").map(numeros_array).unwrap_or_default();
            Ok(FuncionTinte::Cosida {
                dominio,
                bounds,
                encode,
                funciones,
            })
        }
        _ => Err(format!(
            "función de tipo {} no soportada (el tipo 4 es una calculadora PostScript)",
            tipo
        )),
    }
}

/// Evalúa una función resuelta con los valores de entrada (ya en su
/// dominio). Devuelve los valores de salida (en su rango).
pub(crate) fn evaluar_funcion(f: &FuncionTinte, entradas: &[f32]) -> Vec<f32> {
    match f {
        FuncionTinte::Exponencial {
            dominio,
            c0,
            c1,
            n,
            rango,
        } => {
            let x = entradas
                .first()
                .copied()
                .unwrap_or(0.0)
                .clamp(dominio.0, dominio.1);
            let xn = if (dominio.1 - dominio.0).abs() > 1e-6 {
                (x - dominio.0) / (dominio.1 - dominio.0)
            } else {
                0.0
            };
            let p = xn.powf(*n);
            let mut out: Vec<f32> =
                c0.iter().zip(c1.iter()).map(|(a, b)| a + p * (b - a)).collect();
            for (j, v) in out.iter_mut().enumerate() {
                if let (Some(r0), Some(r1)) = (rango.get(2 * j), rango.get(2 * j + 1)) {
                    *v = v.clamp(*r0, *r1);
                } else {
                    *v = v.clamp(0.0, 1.0);
                }
            }
            out
        }
        FuncionTinte::Muestreada {
            dominio,
            rango,
            size,
            bpc,
            encode,
            decode,
            muestras,
        } => {
            let m = size.len();
            let n_out = if rango.len() >= 2 { rango.len() / 2 } else { 0 };
            if n_out == 0 {
                return Vec::new();
            }
            // Coordenada codificada por dimensión y su parte fraccionaria.
            let mut base = vec![0usize; m];
            let mut frac = vec![0.0f32; m];
            for i in 0..m {
                let (d0, d1) = (
                    dominio.get(2 * i).copied().unwrap_or(0.0),
                    dominio.get(2 * i + 1).copied().unwrap_or(1.0),
                );
                let x = entradas.get(i).copied().unwrap_or(0.0).clamp(d0, d1);
                let e0 = encode.get(2 * i).copied().unwrap_or(0.0);
                let e1 = encode
                    .get(2 * i + 1)
                    .copied()
                    .unwrap_or(size[i] as f32 - 1.0);
                let mut e = if (d1 - d0).abs() > 1e-6 {
                    e0 + (x - d0) * (e1 - e0) / (d1 - d0)
                } else {
                    e0
                };
                e = e.clamp(0.0, size[i] as f32 - 1.0);
                let mut k = e.floor() as usize;
                let mut fr = e - k as f32;
                if k + 1 >= size[i] {
                    k = size[i] - 1;
                    fr = 0.0;
                }
                base[i] = k;
                frac[i] = fr;
            }
            // Interpolación multilineal sobre los 2^m vértices.
            let leer = |indice: usize| -> f32 {
                let bit = indice * (*bpc as usize);
                let mut v: u32 = 0;
                for k in 0..*bpc as usize {
                    let b = bit + k;
                    let byte = muestras.get(b / 8).copied().unwrap_or(0);
                    v = (v << 1) | (((byte >> (7 - (b % 8))) & 1) as u32);
                }
                v as f32 / ((1u32 << bpc) - 1) as f32
            };
            let mut out = vec![0.0f32; n_out];
            let n_vertices = 1usize << m;
            for vert in 0..n_vertices {
                let mut peso = 1.0f32;
                let mut indice = 0usize;
                for i in 0..m {
                    let bit = (vert >> i) & 1;
                    let k = base[i] + bit;
                    peso *= if bit == 1 { frac[i] } else { 1.0 - frac[i] };
                    indice = indice * size[i] + k;
                }
                if peso == 0.0 {
                    continue;
                }
                for j in 0..n_out {
                    out[j] += peso * leer(indice * n_out + j);
                }
            }
            for j in 0..n_out {
                let (d0, d1) = (
                    decode.get(2 * j).copied().unwrap_or(0.0),
                    decode.get(2 * j + 1).copied().unwrap_or(1.0),
                );
                let (r0, r1) = (
                    rango.get(2 * j).copied().unwrap_or(0.0),
                    rango.get(2 * j + 1).copied().unwrap_or(1.0),
                );
                out[j] = (d0 + out[j] * (d1 - d0)).clamp(r0, r1);
            }
            out
        }
        FuncionTinte::Cosida {
            dominio,
            bounds,
            encode,
            funciones,
        } => {
            let x = entradas
                .first()
                .copied()
                .unwrap_or(0.0)
                .clamp(dominio.0, dominio.1);
            // Subfunción por los límites: el primer bound mayor que x.
            let mut idx = 0usize;
            for (i, b) in bounds.iter().enumerate() {
                if x < *b {
                    idx = i;
                    break;
                }
                idx = i + 1;
            }
            if idx >= funciones.len() {
                idx = funciones.len() - 1;
            }
            let b0 = if idx == 0 { dominio.0 } else { bounds[idx - 1] };
            let b1 = if idx < bounds.len() {
                bounds[idx]
            } else {
                dominio.1
            };
            let e0 = encode.get(2 * idx).copied().unwrap_or(0.0);
            let e1 = encode.get(2 * idx + 1).copied().unwrap_or(1.0);
            let xp = if (b1 - b0).abs() > 1e-6 {
                e0 + (x - b0) * (e1 - e0) / (b1 - b0)
            } else {
                e0
            };
            evaluar_funcion(&funciones[idx], &[xp])
        }
    }
}

/// Lab -> RGB (v0.17): Lab está definido respecto a su punto blanco
/// (D50 por defecto); se adapta a D65 (sRGB) con Bradford.
pub(crate) fn lab_a_rgb(l: f32, a: f32, b: f32, wp: (f32, f32, f32)) -> (u8, u8, u8) {
    let fy = (l + 16.0) / 116.0;
    let fx = fy + a / 500.0;
    let fz = fy - b / 200.0;
    let f = |t: f32| -> f32 {
        let d = 6.0 / 29.0;
        if t > d {
            t * t * t
        } else {
            3.0 * d * d * (t - 4.0 / 29.0)
        }
    };
    let (x, y, z) = (wp.0 * f(fx), wp.1 * f(fy), wp.2 * f(fz));
    // Adaptación D50 -> D65 (Bradford); si el punto blanco ya es D65
    // (o muy cercano), no se adapta.
    let (x, y, z) = if (wp.0 - 0.9505).abs() < 0.01 && (wp.2 - 1.0890).abs() < 0.01 {
        (x, y, z)
    } else {
        (
            0.9555766 * x - 0.0230393 * y + 0.0631636 * z,
            -0.0282895 * x + 1.0099416 * y + 0.0210077 * z,
            0.0122982 * x - 0.0204830 * y + 1.3299098 * z,
        )
    };
    // XYZ -> sRGB lineal -> gamma.
    let rl = 3.24096994 * x - 1.53738318 * y - 0.49861076 * z;
    let gl = -0.96924364 * x + 1.8759675 * y + 0.04155506 * z;
    let bl = 0.05563008 * x - 0.20397696 * y + 1.05697151 * z;
    let gamma = |c: f32| -> u8 {
        let c = if c <= 0.0031308 {
            12.92 * c
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (c.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    (gamma(rl), gamma(gl), gamma(bl))
}

/// Espacio de color resuelto de /Resources /ColorSpace (v0.17): el
/// que entiende `sc`/`scn` para el color del texto. Los espacios
/// con transformación de tinte guardan su función ya resuelta.
#[derive(Debug, Clone)]
pub(crate) enum EspacioColorResuelto {
    Rgb,
    Gris,
    Cmyk,
    Otro,
    Lab {
        punto_blanco: (f32, f32, f32),
        rango: [f32; 4],
    },
    Separacion {
        base: Box<EspacioColorResuelto>,
        funcion: FuncionTinte,
    },
    DeviceN {
        base: Box<EspacioColorResuelto>,
        funcion: FuncionTinte,
        n: usize,
    },
}

/// Resuelve un objeto de espacio de color (nombre, array o referencia).
pub(crate) fn resolver_espacio_color(doc: &Document, obj: &Object) -> EspacioColorResuelto {
    match obj {
        Object::Name(n) => match String::from_utf8_lossy(n).as_ref() {
            "DeviceRGB" | "CalRGB" => EspacioColorResuelto::Rgb,
            "DeviceGray" | "CalGray" => EspacioColorResuelto::Gris,
            "DeviceCMYK" => EspacioColorResuelto::Cmyk,
            _ => EspacioColorResuelto::Otro,
        },
        Object::Array(arr) => {
            let primero = arr.first().map(nombre_a_str).unwrap_or_default();
            match primero.as_str() {
                "Indexed" | "IndexedBase" => {
                    if arr.len() >= 2 {
                        resolver_espacio_color(doc, &arr[1])
                    } else {
                        EspacioColorResuelto::Otro
                    }
                }
                "ICCBased" => {
                    if let Some(Object::Reference(id)) = arr.get(1) {
                        if let Ok(o) = doc.get_object(*id) {
                            if let Ok(s) = o.as_stream() {
                                if let Ok(alt) = s.dict.get(b"Alternate") {
                                    return resolver_espacio_color(doc, alt);
                                }
                            }
                        }
                    }
                    EspacioColorResuelto::Rgb
                }
                "Lab" => {
                    let mut wp = (0.9642, 1.0, 0.8251);
                    let mut rango = [-100.0, 100.0, -100.0, 100.0];
                    if let Some(d) = arr
                        .get(1)
                        .and_then(|o| resolver(doc, o))
                        .and_then(|o| o.as_dict().ok())
                    {
                        if let Some(v) = dict_get(d, b"WhitePoint").map(numeros_array) {
                            if v.len() >= 3 {
                                wp = (v[0], v[1], v[2]);
                            }
                        }
                        if let Some(v) = dict_get(d, b"Range").map(numeros_array) {
                            if v.len() >= 4 {
                                rango = [v[0], v[1], v[2], v[3]];
                            }
                        }
                    }
                    EspacioColorResuelto::Lab {
                        punto_blanco: wp,
                        rango,
                    }
                }
                "Separation" => {
                    if arr.len() < 4 {
                        return EspacioColorResuelto::Otro;
                    }
                    let base = resolver_espacio_color(doc, &arr[2]);
                    match leer_funcion(doc, &arr[3]) {
                        Ok(funcion) => EspacioColorResuelto::Separacion {
                            base: Box::new(base),
                            funcion,
                        },
                        Err(_) => EspacioColorResuelto::Otro,
                    }
                }
                "DeviceN" => {
                    if arr.len() < 4 {
                        return EspacioColorResuelto::Otro;
                    }
                    let n = arr
                        .get(1)
                        .and_then(|o| o.as_array().ok())
                        .map(|a| a.len())
                        .unwrap_or(0);
                    let base = resolver_espacio_color(doc, &arr[2]);
                    match leer_funcion(doc, &arr[3]) {
                        Ok(funcion) => EspacioColorResuelto::DeviceN {
                            base: Box::new(base),
                            funcion,
                            n,
                        },
                        Err(_) => EspacioColorResuelto::Otro,
                    }
                }
                _ => EspacioColorResuelto::Otro,
            }
        }
        Object::Reference(id) => match doc.get_object(*id) {
            Ok(o) => resolver_espacio_color(doc, o),
            Err(_) => EspacioColorResuelto::Otro,
        },
        _ => EspacioColorResuelto::Otro,
    }
}

/// Componentes (0-1, o unidades Lab) de un espacio resuelto a RGB 0-255.
pub(crate) fn componentes_espacio_a_rgb(espacio: &EspacioColorResuelto, vals: &[f32]) -> (u8, u8, u8) {
    match espacio {
        EspacioColorResuelto::Gris => {
            let g = (vals.first().copied().unwrap_or(0.0).clamp(0.0, 1.0) * 255.0).round()
                as u8;
            (g, g, g)
        }
        EspacioColorResuelto::Cmyk => {
            let (c, m, y, k) = (
                vals.first().copied().unwrap_or(0.0),
                vals.get(1).copied().unwrap_or(0.0),
                vals.get(2).copied().unwrap_or(0.0),
                vals.get(3).copied().unwrap_or(0.0),
            );
            cmyk_a_rgb_u8(c, m, y, k)
        }
        EspacioColorResuelto::Lab { punto_blanco, .. } => {
            let (l, a, bb) = (
                vals.first().copied().unwrap_or(0.0),
                vals.get(1).copied().unwrap_or(0.0),
                vals.get(2).copied().unwrap_or(0.0),
            );
            lab_a_rgb(l, a, bb, *punto_blanco)
        }
        _ => {
            let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            (
                b(vals.first().copied().unwrap_or(0.0)),
                b(vals.get(1).copied().unwrap_or(0.0)),
                b(vals.get(2).copied().unwrap_or(0.0)),
            )
        }
    }
}

/// Color RGB (0-1) de los operandos de `sc`/`scn` en un espacio
/// resuelto. None si el espacio no tiene equivalente (Otro) o faltan
/// operandos: el color vigente se queda como estaba (negro por
/// defecto), como antes.
pub(crate) fn color_desde_sc(espacio: &EspacioColorResuelto, v: &[f32]) -> Option<(f32, f32, f32)> {
    let (r, g, b) = match espacio {
        EspacioColorResuelto::Rgb if v.len() >= 3 => (
            v[0].clamp(0.0, 1.0),
            v[1].clamp(0.0, 1.0),
            v[2].clamp(0.0, 1.0),
        ),
        EspacioColorResuelto::Gris if !v.is_empty() => {
            let gris = v[0].clamp(0.0, 1.0);
            (gris, gris, gris)
        }
        EspacioColorResuelto::Cmyk if v.len() >= 4 => {
            let (c, m, y, k) = (v[0], v[1], v[2], v[3]);
            cmyk_a_rgb_f32(c, m, y, k)
        }
        EspacioColorResuelto::Lab { punto_blanco, .. } if v.len() >= 3 => {
            let (r, g, b) = lab_a_rgb(v[0], v[1], v[2], *punto_blanco);
            (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
        }
        EspacioColorResuelto::Separacion { base, funcion } if !v.is_empty() => {
            let comps = evaluar_funcion(funcion, &[v[0]]);
            let (r, g, b) = componentes_espacio_a_rgb(base, &comps);
            (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
        }
        EspacioColorResuelto::DeviceN { base, funcion, n } if v.len() >= *n => {
            let comps = evaluar_funcion(funcion, &v[..*n]);
            let (r, g, b) = componentes_espacio_a_rgb(base, &comps);
            (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
        }
        _ => return None,
    };
    Some((r, g, b))
}

/// Componentes (0-1, o unidades Lab) del espacio base de una imagen
/// Separation/DeviceN a RGB 0-255. Es el equivalente de
/// `componentes_espacio_a_rgb` para `EspacioMuestras` (el de texto
/// usa `EspacioColorResuelto`).
pub(crate) fn componentes_muestras_a_rgb(espacio: &EspacioMuestras, vals: &[f32]) -> (u8, u8, u8) {
    match espacio {
        EspacioMuestras::Gris => {
            let g = (vals.first().copied().unwrap_or(0.0).clamp(0.0, 1.0) * 255.0).round()
                as u8;
            (g, g, g)
        }
        EspacioMuestras::Cmyk => {
            let (c, m, y, k) = (
                vals.first().copied().unwrap_or(0.0),
                vals.get(1).copied().unwrap_or(0.0),
                vals.get(2).copied().unwrap_or(0.0),
                vals.get(3).copied().unwrap_or(0.0),
            );
            cmyk_a_rgb_u8(c, m, y, k)
        }
        EspacioMuestras::Lab { punto_blanco, .. } => {
            let (l, a, bb) = (
                vals.first().copied().unwrap_or(0.0),
                vals.get(1).copied().unwrap_or(0.0),
                vals.get(2).copied().unwrap_or(0.0),
            );
            lab_a_rgb(l, a, bb, *punto_blanco)
        }
        _ => {
            let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            (
                b(vals.first().copied().unwrap_or(0.0)),
                b(vals.get(1).copied().unwrap_or(0.0)),
                b(vals.get(2).copied().unwrap_or(0.0)),
            )
        }
    }
}

/// Estado gráfico extendido (/ExtGState) de los recursos (v0.17,
/// Paquete D): opacidad de relleno (ca), de trazo (CA), modo de
/// fusión (BM) y presencia de máscara de suavizado (SMask). Solo se
/// guardan los campos presentes; los ausentes no cambian el estado.
#[derive(Debug, Clone)]
pub(crate) struct ExtGState {
    pub(crate) ca: Option<f32>,
    pub(crate) ca_trazo: Option<f32>,
    pub(crate) bm: Option<String>,
    pub(crate) smask: bool,
}
pub(crate) enum EspacioMuestras {
    Gris,
    Rgb,
    Cmyk,
    Indexado {
        base: Box<EspacioMuestras>,
        paleta: Vec<u8>,
    },
    /// CIE Lab (v0.17, Paquete D): punto blanco y rango a/b.
    Lab {
        punto_blanco: (f32, f32, f32),
        rango: [f32; 4],
    },
    /// Color plano (spot) con transformación de tinte (v0.17).
    Separacion {
        base: Box<EspacioMuestras>,
        funcion: FuncionTinte,
    },
    /// Varios colorantes con transformación de tinte (v0.17).
    DeviceN {
        base: Box<EspacioMuestras>,
        funcion: FuncionTinte,
        n: usize,
    },
}

pub(crate) fn componentes_de(espacio: &EspacioMuestras) -> u32 {
    match espacio {
        EspacioMuestras::Gris => 1,
        EspacioMuestras::Rgb => 3,
        EspacioMuestras::Cmyk => 4,
        EspacioMuestras::Indexado { .. } => 1,
        EspacioMuestras::Lab { .. } => 3,
        EspacioMuestras::Separacion { .. } => 1,
        EspacioMuestras::DeviceN { n, .. } => *n as u32,
    }
}

/// Convierte un espacio resuelto (texto) a espacio de muestras
/// (imagen). El índice (paleta) no se convierte aquí: lo resuelve
/// `espacio_muestras` directamente.
pub(crate) fn espacio_muestras_desde_resuelto(
    r: &EspacioColorResuelto,
) -> Result<EspacioMuestras, String> {
    match r {
        EspacioColorResuelto::Rgb => Ok(EspacioMuestras::Rgb),
        EspacioColorResuelto::Gris => Ok(EspacioMuestras::Gris),
        EspacioColorResuelto::Cmyk => Ok(EspacioMuestras::Cmyk),
        EspacioColorResuelto::Lab {
            punto_blanco,
            rango,
        } => Ok(EspacioMuestras::Lab {
            punto_blanco: *punto_blanco,
            rango: *rango,
        }),
        EspacioColorResuelto::Separacion { base, funcion } => {
            Ok(EspacioMuestras::Separacion {
                base: Box::new(espacio_muestras_desde_resuelto(base)?),
                funcion: funcion.clone(),
            })
        }
        EspacioColorResuelto::DeviceN { base, funcion, n } => {
            Ok(EspacioMuestras::DeviceN {
                base: Box::new(espacio_muestras_desde_resuelto(base)?),
                funcion: funcion.clone(),
                n: *n,
            })
        }
        EspacioColorResuelto::Otro => Err("espacio de color no soportado".to_string()),
    }
}

/// Resuelve el espacio de color de una imagen.
pub(crate) fn espacio_muestras(doc: &Document, obj: &Object) -> Result<EspacioMuestras, String> {
    match obj {
        Object::Name(n) => {
            let s = String::from_utf8_lossy(n);
            match s.as_ref() {
                "DeviceGray" | "CalGray" => Ok(EspacioMuestras::Gris),
                "DeviceRGB" | "CalRGB" => Ok(EspacioMuestras::Rgb),
                "DeviceCMYK" => Ok(EspacioMuestras::Cmyk),
                _ => Err(format!("espacio de color {} no soportado", s)),
            }
        }
        Object::Array(arr) => {
            let primero = arr.first().map(nombre_a_str).unwrap_or_default();
            match primero.as_str() {
                "Indexed" | "IndexedBase" => {
                    if arr.len() < 4 {
                        return Err("Indexed sin paleta".to_string());
                    }
                    let base = espacio_muestras(doc, &arr[1])?;
                    let lookup = match &arr[3] {
                        Object::String(bytes, _) => bytes.clone(),
                        Object::Reference(id) => {
                            let o = doc
                                .get_object(*id)
                                .map_err(|e| e.to_string())?;
                            match o.as_stream() {
                                Ok(s) => descomprimir_stream(s),
                                Err(_) => {
                                    return Err("paleta Indexed no legible".to_string());
                                }
                            }
                        }
                        _ => return Err("paleta Indexed no legible".to_string()),
                    };
                    Ok(EspacioMuestras::Indexado {
                        base: Box::new(base),
                        paleta: lookup,
                    })
                }
                "ICCBased" => {
                    if let Some(Object::Reference(id)) = arr.get(1) {
                        if let Ok(o) = doc.get_object(*id) {
                            if let Ok(s) = o.as_stream() {
                                if let Ok(alt) = s.dict.get(b"Alternate") {
                                    return espacio_muestras(doc, alt);
                                }
                            }
                        }
                    }
                    Ok(EspacioMuestras::Rgb)
                }
                // Lab, Separation y DeviceN (v0.17, Paquete D): se
                // resuelven con el mismo camino que el color de texto.
                "Lab" | "Separation" | "DeviceN" => {
                    let resuelto = resolver_espacio_color(doc, obj);
                    espacio_muestras_desde_resuelto(&resuelto)
                }
                _ => Err(format!("espacio de color {} no soportado", primero)),
            }
        }
        Object::Reference(id) => {
            let o = doc.get_object(*id).map_err(|e| e.to_string())?;
            espacio_muestras(doc, o)
        }
        _ => Err("espacio de color no reconocido".to_string()),
    }
}
