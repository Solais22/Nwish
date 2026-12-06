//! Pdf reparacion (v0.36, Part B).
//!
//! Código movido sin cambios desde su módulo original; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use lopdf::{Dictionary, Document, Object};
use crate::pdf_entrada_filtros::descomprimir_stream;
use std::collections::HashMap;

/// Repara números de generación inválidos (> 65535) en las entradas de
/// la tabla xref. Cada entrada mide 20 bytes: 10 dígitos de offset,
/// espacio, 5 dígitos de generación, espacio, `f`/`n`. Solo se tocan
/// las entradas entre el último `xref` y el `trailer`; el reemplazo
/// (65535) tiene la misma longitud, así que ningún offset cambia.
pub(crate) fn reparar_xref_generacion(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    // Última tabla xref del archivo (puede haber varias por
    // actualizaciones incrementales; la última es la vigente). Se busca
    // "xref" al inicio de una línea: "startxref" también contiene la
    // palabra, pero no es la tabla.
    let ini_lf = bytes
        .windows(6)
        .rposition(|w| w == b"\nxref\n")
        .map(|i| i + 6);
    let ini_crlf = bytes
        .windows(7)
        .rposition(|w| w == b"\nxref\r\n")
        .map(|i| i + 7);
    let Some(inicio) = ini_lf.into_iter().chain(ini_crlf).max() else {
        return out;
    };
    let fin = bytes[inicio..]
        .windows(7)
        .position(|w| w == b"trailer")
        .map(|i| inicio + i)
        .unwrap_or(bytes.len());
    let mut i = inicio;
    while i + 18 <= fin {
        let offset_ok = out[i..i + 10].iter().all(|b| b.is_ascii_digit());
        let gen_ok = out[i + 11..i + 16].iter().all(|b| b.is_ascii_digit());
        if offset_ok
            && out[i + 10] == b' '
            && gen_ok
            && out[i + 16] == b' '
            && (out[i + 17] == b'f' || out[i + 17] == b'n')
        {
            let gen: u32 = std::str::from_utf8(&out[i + 11..i + 16])
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            if gen > 65535 {
                out[i + 11..i + 16].copy_from_slice(b"65535");
            }
            // La entrada mide 20 bytes (18 del patrón + 2 de fin de línea).
            i += 20;
        } else {
            i += 1;
        }
    }
    out
}

/// Busca `aguja` en `bytes` a partir de `desde`: devuelve el offset
/// del primer hallazgo, o None. Búsqueda lineal simple (sin
/// dependencias nuevas); los archivos que se reparan son pequeños.
pub(crate) fn buscar_bytes(bytes: &[u8], desde: usize, aguja: &[u8]) -> Option<usize> {
    if aguja.is_empty() || bytes.len() < aguja.len() || desde > bytes.len() - aguja.len() {
        return None;
    }
    bytes[desde..]
        .windows(aguja.len())
        .position(|w| w == aguja)
        .map(|p| desde + p)
}

/// Lee un entero decimal (con signo opcional) en `seg` desde `pos`:
/// devuelve (valor, fin).
pub(crate) fn leer_entero(seg: &[u8], mut pos: usize) -> Option<(i64, usize)> {
    let mut neg = false;
    if pos < seg.len() && seg[pos] == b'-' {
        neg = true;
        pos += 1;
    }
    let ini = pos;
    let mut valor: i64 = 0;
    while pos < seg.len() && seg[pos].is_ascii_digit() {
        valor = valor
            .saturating_mul(10)
            .saturating_add((seg[pos] - b'0') as i64);
        pos += 1;
    }
    if pos == ini {
        return None;
    }
    Some((if neg { -valor } else { valor }, pos))
}

/// Escanea el archivo buscando cabeceras de objeto indirecto
/// (`N G obj`) y devuelve, por número de objeto, su offset y su
/// generación. Si un número aparece varias veces (actualizaciones
/// incrementales), manda la ÚLTIMA aparición: es la versión vigente.
/// Solo se aceptan cabeceras precedidas por inicio de archivo o por
/// un blanco y seguidas por un blanco, y cuyo contenido empieza como
/// un objeto válido (dict, array, cadena, nombre, número, true/false/
/// null): así no se traga un "12 0 obj" que viva dentro de un texto
/// o de un stream binario.
pub(crate) fn escanear_objetos(bytes: &[u8]) -> HashMap<u32, (usize, u16)> {
    let mut objetos: HashMap<u32, (usize, u16)> = HashMap::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        if i > 0 && !matches!(bytes[i - 1], b' ' | b'\t' | b'\r' | b'\n') {
            i += 1;
            continue;
        }
        let (num, j) = match leer_entero(bytes, i) {
            Some((n, j)) if n >= 0 => (n as u64, j),
            _ => {
                i += 1;
                continue;
            }
        };
        let mut k = j;
        while k < bytes.len() && matches!(bytes[k], b' ' | b'\t') {
            k += 1;
        }
        let (gen, k2) = match leer_entero(bytes, k) {
            Some((g, k2)) if g >= 0 => (g as u64, k2),
            _ => {
                i = j;
                continue;
            }
        };
        let mut l = k2;
        while l < bytes.len() && matches!(bytes[l], b' ' | b'\t') {
            l += 1;
        }
        if l + 3 > bytes.len() || &bytes[l..l + 3] != b"obj" {
            i = j;
            continue;
        }
        let tras = l + 3;
        if tras < bytes.len() && !matches!(bytes[tras], b' ' | b'\t' | b'\r' | b'\n') {
            i = j;
            continue;
        }
        let mut m = tras;
        while m < bytes.len() && matches!(bytes[m], b' ' | b'\t' | b'\r' | b'\n') {
            m += 1;
        }
        let vale = if m >= bytes.len() {
            false
        } else {
            match bytes[m] {
                b'<' | b'[' | b'(' | b'/' => true,
                b'0'..=b'9' | b'-' | b'+' | b'.' => true,
                b't' => bytes[m..].starts_with(b"true"),
                b'f' => bytes[m..].starts_with(b"false"),
                b'n' => bytes[m..].starts_with(b"null"),
                _ => false,
            }
        };
        if vale && num <= u32::MAX as u64 && gen <= 65535 {
            objetos.insert(num as u32, (i, gen as u16));
        }
        i = j;
    }
    objetos
}

/// Parsea el diccionario de un objeto indirecto que empieza en
/// `inicio` (offset de "N G obj"): devuelve (inicio_dict, fin_dict,
/// inicio_datos_stream) donde fin_dict es el offset tras el ">>" de
/// cierre e inicio_datos_stream es Some(offset del primer byte de
/// datos) si tras el dict viene "stream" + EOL. None si el objeto no
/// empieza por un diccionario o el dict no está balanceado. Las
/// cadenas literales (...) con paréntesis anidados y escapes, y las
/// hexadecimales <...>, se saltan sin confundirlas con dicts.
/// Devuelve (inicio_dict, fin_dict, inicio_datos, falta_stream):
/// inicio_datos es None si el objeto no es un stream; falta_stream
/// es true (v0.28) si el dict va seguido directamente por los datos
/// sin la palabra "stream" (con /Length directo que coincide con la
/// longitud real medida).
pub(crate) fn dict_y_stream(bytes: &[u8], inicio: usize) -> Option<(usize, usize, Option<usize>, bool)> {
    let mut i = inicio;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    if i + 3 > bytes.len() || &bytes[i..i + 3] != b"obj" {
        return None;
    }
    i += 3;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    if i + 2 > bytes.len() || &bytes[i..i + 2] != b"<<" {
        return None;
    }
    let inicio_dict = i;
    let mut prof = 0i32;
    let mut j = i;
    while j < bytes.len() {
        if bytes[j] == b'(' {
            let mut p = 1i32;
            j += 1;
            while j < bytes.len() && p > 0 {
                match bytes[j] {
                    b'\\' => j += 2,
                    b'(' => {
                        p += 1;
                        j += 1;
                    }
                    b')' => {
                        p -= 1;
                        j += 1;
                    }
                    _ => j += 1,
                }
            }
        } else if j + 1 < bytes.len() && &bytes[j..j + 2] == b"<<" {
            prof += 1;
            j += 2;
        } else if j + 1 < bytes.len() && &bytes[j..j + 2] == b">>" {
            prof -= 1;
            j += 2;
            if prof == 0 {
                let fin_dict = j;
                let mut k = fin_dict;
                while k < bytes.len() && matches!(bytes[k], b' ' | b'\t' | b'\r' | b'\n') {
                    k += 1;
                }
                if k + 6 <= bytes.len() && &bytes[k..k + 6] == b"stream" {
                    let tras = k + 6;
                    let datos = if tras + 1 < bytes.len() && &bytes[tras..tras + 2] == b"\r\n" {
                        Some(tras + 2)
                    } else if tras < bytes.len() && (bytes[tras] == b'\n' || bytes[tras] == b'\r')
                    {
                        Some(tras + 1)
                    } else {
                        None
                    };
                    return Some((inicio_dict, fin_dict, datos, false));
                }
                // Sin la palabra "stream" (v0.28): el dict va seguido
                // directamente por los datos y luego "endstream".
                // Solo se acepta si el dict trae /Length directo y
                // coincide con la longitud real medida (±2 por el
                // salto de línea final): ningún dict normal va seguido
                // de datos que terminen en "endstream" con la longitud
                // exacta, así que no hay falsos positivos.
                if let Some(ValorLength::Directo(_, _, decl)) =
                    valor_length(bytes, inicio_dict, fin_dict)
                {
                    if decl >= 0 {
                        if let Some((real, _, _)) = longitud_real_stream(bytes, k) {
                            if (decl as usize).abs_diff(real) <= 2 {
                                return Some((inicio_dict, fin_dict, Some(k), true));
                            }
                        }
                    }
                }
                return Some((inicio_dict, fin_dict, None, false));
            }
        } else if bytes[j] == b'<' {
            j += 1;
            while j < bytes.len() && bytes[j] != b'>' {
                j += 1;
            }
            if j < bytes.len() {
                j += 1;
            }
        } else {
            j += 1;
        }
    }
    None
}

/// Lo que sigue a un "endstream" (tras blancos) y no es "endobj"
/// pero sí un final de objeto creíble (v0.18, ítem 8): el archivo
/// perdió el "endobj" de este stream (truncado o dañado) y el stream
/// termina justo antes de otro objeto, de la xref/trailer o del fin
/// del archivo. Un "endstream" dentro de los datos (p. ej. en una
/// cadena literal) no va seguido de ninguna de estas cosas, así que
/// no se confunde con el final real.
pub(crate) fn tras_endstream_relajado(bytes: &[u8], k: usize) -> bool {
    if k >= bytes.len() {
        return true; // Fin del archivo.
    }
    for palabra in [b"xref".as_slice(), b"trailer", b"startxref", b"%%EOF"] {
        if k + palabra.len() <= bytes.len() && &bytes[k..k + palabra.len()] == palabra {
            return true;
        }
    }
    // Inicio de otro objeto: "N G obj".
    let mut j = k;
    while j < bytes.len() && bytes[j].is_ascii_digit() {
        j += 1;
    }
    if j == k {
        return false;
    }
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
        j += 1;
    }
    let mut l = j;
    while l < bytes.len() && bytes[l].is_ascii_digit() {
        l += 1;
    }
    if l == j {
        return false;
    }
    while l < bytes.len() && matches!(bytes[l], b' ' | b'\t') {
        l += 1;
    }
    l + 3 <= bytes.len() && &bytes[l..l + 3] == b"obj"
}

/// Longitud real de los datos de un stream que empiezan en
/// `inicio_datos`: (longitud, fin de la palabra "endstream", ¿le
/// sigue "endobj"?). Se acepta el primer "endstream" que venga
/// seguido (tras blancos) por "endobj"; si ninguno lo trae, se acepta
/// el primer "endstream" con un final relajado (ver
/// `tras_endstream_relajado`): en ese caso el "endobj" falta y
/// `reparar_longitudes` lo inserta. None si no hay un final fiable
/// (p. ej. archivo truncado en mitad del stream).
pub(crate) fn longitud_real_stream(bytes: &[u8], inicio_datos: usize) -> Option<(usize, usize, bool)> {
    let mut pos = inicio_datos;
    let mut relajado: Option<(usize, usize)> = None;
    while let Some(cand) = buscar_bytes(bytes, pos, b"endstream") {
        let mut k = cand + 9;
        let mut saltados = 0;
        while k < bytes.len() && saltados < 16 && matches!(bytes[k], b' ' | b'\t' | b'\r' | b'\n')
        {
            k += 1;
            saltados += 1;
        }
        if k + 6 <= bytes.len() && &bytes[k..k + 6] == b"endobj" {
            let mut fin = cand;
            if fin >= 2 && &bytes[fin - 2..fin] == b"\r\n" {
                fin -= 2;
            } else if fin >= 1 && (bytes[fin - 1] == b'\n' || bytes[fin - 1] == b'\r') {
                fin -= 1;
            }
            if fin < inicio_datos {
                return None;
            }
            return Some((fin - inicio_datos, cand + 9, true));
        }
        if relajado.is_none() && tras_endstream_relajado(bytes, k) {
            let mut fin = cand;
            if fin >= 2 && &bytes[fin - 2..fin] == b"\r\n" {
                fin -= 2;
            } else if fin >= 1 && (bytes[fin - 1] == b'\n' || bytes[fin - 1] == b'\r') {
                fin -= 1;
            }
            if fin >= inicio_datos {
                relajado = Some((fin - inicio_datos, cand + 9));
            }
        }
        pos = cand + 9;
    }
    relajado.map(|(len, fin)| (len, fin, false))
}

/// Longitud de un stream sin "endstream" (v0.26, triaje del corpus:
/// T02-05-01_014): los datos llegan hasta el "endobj" que cierra el
/// objeto. Devuelve (longitud real, posición donde insertar el
/// "endstream" que falta: justo tras el último byte de datos).
pub(crate) fn longitud_stream_sin_endstream(bytes: &[u8], inicio_datos: usize) -> Option<(usize, usize)> {
    let pos_endobj = buscar_bytes(bytes, inicio_datos, b"endobj")?;
    let mut fin = pos_endobj;
    while fin > inicio_datos && matches!(bytes[fin - 1], b' ' | b'\t' | b'\r' | b'\n') {
        fin -= 1;
    }
    if fin <= inicio_datos {
        return None;
    }
    Some((fin - inicio_datos, fin))
}

/// Valor de /Length dentro del dict [inicio_dict, fin_dict).
pub(crate) enum ValorLength {
    /// Número directo: (inicio, fin, valor).
    Directo(usize, usize, i64),
    /// Referencia "N G R": (inicio, fin, (num, gen)).
    Indirecto(usize, usize, (u32, u16)),
    /// La clave existe pero el valor no se entiende: no se toca.
    Raro,
}

pub(crate) fn valor_length(bytes: &[u8], inicio_dict: usize, fin_dict: usize) -> Option<ValorLength> {
    let mut pos = buscar_bytes(bytes, inicio_dict, b"/Length")?;
    if pos >= fin_dict {
        return None;
    }
    // La clave debe ser un nombre completo: tras ella, un blanco.
    let tras = pos + 7;
    if tras < fin_dict && !matches!(bytes[tras], b' ' | b'\t' | b'\r' | b'\n') {
        // "/LengthX": no es la clave; buscar la siguiente.
        let mut p = pos + 1;
        while let Some(rel) = buscar_bytes(bytes, p, b"/Length") {
            let q = p + rel;
            if q >= fin_dict {
                return None;
            }
            let t = q + 7;
            if t < fin_dict && !matches!(bytes[t], b' ' | b'\t' | b'\r' | b'\n') {
                p = q + 1;
                continue;
            }
            pos = q;
            break;
        }
        if pos >= fin_dict {
            return None;
        }
    }
    let mut j = pos + 7;
    while j < fin_dict && matches!(bytes[j], b' ' | b'\t' | b'\r' | b'\n') {
        j += 1;
    }
    let (n, j2) = leer_entero(bytes, j)?;
    // /Length con decimales (v0.26, triaje del corpus: "/Length 61.5"
    // en T02-05-01_015): el entero se leía bien, pero el parche solo
    // cubría "61" y dejaba ".5", así que el valor seguía siendo un
    // flotante y lopdf rechazaba el stream. Se extiende el rango sobre
    // la parte fraccionaria para reescribir el valor entero.
    let mut j2 = j2;
    if j2 < fin_dict
        && bytes[j2] == b'.'
        && j2 + 1 < fin_dict
        && bytes[j2 + 1].is_ascii_digit()
    {
        j2 += 1;
        while j2 < fin_dict && bytes[j2].is_ascii_digit() {
            j2 += 1;
        }
    }
    // Referencia indirecta "N G R": tras N viene la generación y la R.
    let mut k = j2;
    while k < fin_dict && matches!(bytes[k], b' ' | b'\t' | b'\r' | b'\n') {
        k += 1;
    }
    if let Some((g, k2)) = leer_entero(bytes, k) {
        let mut l = k2;
        while l < fin_dict && matches!(bytes[l], b' ' | b'\t' | b'\r' | b'\n') {
            l += 1;
        }
        if l < fin_dict
            && bytes[l] == b'R'
            && n >= 0
            && n <= u32::MAX as i64
            && g >= 0
            && g <= 65535
        {
            return Some(ValorLength::Indirecto(j, l + 1, (n as u32, g as u16)));
        }
    }
    if j2 > j {
        return Some(ValorLength::Directo(j, j2, n));
    }
    Some(ValorLength::Raro)
}

/// Entero que contiene un objeto indirecto que es solo un número
/// (`N G obj 123 endobj`), como los objetos de longitud.
pub(crate) fn entero_objeto(bytes: &[u8], inicio: usize) -> Option<i64> {
    let mut i = inicio;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    if i + 3 > bytes.len() || &bytes[i..i + 3] != b"obj" {
        return None;
    }
    let mut j = i + 3;
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t' | b'\r' | b'\n') {
        j += 1;
    }
    leer_entero(bytes, j).map(|(n, _)| n)
}

/// Corrige los /Length de los streams cuyo valor declarado no coincide
/// con su longitud real (o que no lo traen). lopdf 0.31 lee un stream
/// tomando exactamente `length` bytes y exigiendo "endstream" detrás:
/// con un /Length corto (p. ej. calculado antes de convertir los
/// saltos de línea a CRLF, o a 0), el parseo del stream falla y el
/// objeto queda como un dict sin contenido — la página sale vacía sin
/// avisar. Los parches se aplican de atrás hacia delante para no
/// invalidar los offsets de los anteriores; la xref se reconstruye
/// después sobre los bytes ya parcheados.
pub(crate) fn reparar_longitudes(bytes: &[u8], objetos: &HashMap<u32, (usize, u16)>) -> Vec<u8> {
    let mut parches: Vec<(usize, usize, Vec<u8>)> = Vec::new();
    for (_num, (off, _gen)) in objetos {
        let Some((inicio_dict, fin_dict, datos, falta_stream)) =
            dict_y_stream(bytes, *off)
        else {
            continue;
        };
        let Some(inicio_datos) = datos else {
            continue;
        };
        // Sin la palabra "stream" (v0.28): se inserta antes de los
        // datos para que lopdf lea el objeto como stream.
        if falta_stream {
            parches.push((inicio_datos, inicio_datos, b"stream\n".to_vec()));
        }
        let longitudes = match longitud_real_stream(bytes, inicio_datos) {
            Some(t) => Some(t),
            // Sin "endstream" (v0.26): los datos llegan hasta el
            // "endobj" que cierra el objeto; se inserta el
            // "endstream" que falta y se corrige el /Length.
            None => match longitud_stream_sin_endstream(bytes, inicio_datos) {
                Some((real2, pos_ins)) => {
                    parches.push((pos_ins, pos_ins, b"\nendstream".to_vec()));
                    Some((real2, pos_ins, true))
                }
                None => None,
            },
        };
        let Some((real, fin_endstream, tiene_endobj)) = longitudes else {
            continue;
        };
        if !tiene_endobj {
            // El stream perdió su "endobj" (v0.18, ítem 8): sin él
            // lopdf no lee el objeto aunque el /Length sea correcto.
            // Se inserta justo tras el "endstream".
            parches.push((fin_endstream, fin_endstream, b"\nendobj".to_vec()));
        }
        match valor_length(bytes, inicio_dict, fin_dict) {
            Some(ValorLength::Directo(v0, v1, decl)) => {
                if decl < 0 || decl as usize != real {
                    parches.push((v0, v1, real.to_string().into_bytes()));
                }
            }
            Some(ValorLength::Indirecto(v0, v1, (num, _gen))) => {
                // Se escribe el valor directo correcto en el dict; el
                // objeto de longitud viejo queda huérfano (no se
                // referencia ya desde ningún sitio).
                let decl = objetos
                    .get(&num)
                    .and_then(|(o, _)| entero_objeto(bytes, *o));
                if decl != Some(real as i64) {
                    parches.push((v0, v1, real.to_string().into_bytes()));
                }
            }
            Some(ValorLength::Raro) => {}
            None => {
                // Sin /Length: se inserta antes del ">>" de cierre.
                let ins = format!(" /Length {} ", real);
                parches.push((fin_dict - 2, fin_dict - 2, ins.into_bytes()));
            }
        }
    }
    parches.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = bytes.to_vec();
    for (v0, v1, nuevo) in parches {
        out.splice(v0..v1, nuevo);
    }
    out
}

/// Datos del trailer vigente de un PDF.
pub(crate) struct RaizPdf {
    root: (u32, u16),
    info: Option<(u32, u16)>,
    encrypt: Option<(u32, u16)>,
    id: Option<Vec<u8>>,
    size: Option<usize>,
}

/// "/Clave N G R" dentro de un segmento de bytes.
pub(crate) fn buscar_referencia(seg: &[u8], clave: &[u8]) -> Option<(u32, u16)> {
    let mut i = 0;
    while let Some(rel) = buscar_bytes(seg, i, clave) {
        let p = i + rel;
        let tras = p + clave.len();
        if tras < seg.len() && !matches!(seg[tras], b' ' | b'\t' | b'\r' | b'\n') {
            i = p + 1;
            continue;
        }
        let mut j = tras;
        while j < seg.len() && matches!(seg[j], b' ' | b'\t' | b'\r' | b'\n') {
            j += 1;
        }
        let (n, j2) = leer_entero(seg, j)?;
        let mut k = j2;
        while k < seg.len() && matches!(seg[k], b' ' | b'\t' | b'\r' | b'\n') {
            k += 1;
        }
        let (g, k2) = leer_entero(seg, k)?;
        let mut l = k2;
        while l < seg.len() && matches!(seg[l], b' ' | b'\t' | b'\r' | b'\n') {
            l += 1;
        }
        if l < seg.len() && seg[l] == b'R' && n >= 0 && n <= u32::MAX as i64 && g >= 0 && g <= 65535
        {
            return Some((n as u32, g as u16));
        }
        i = p + 1;
    }
    None
}

/// "/Clave N" (entero directo) dentro de un segmento.
pub(crate) fn buscar_entero_clave(seg: &[u8], clave: &[u8]) -> Option<usize> {
    let mut i = 0;
    while let Some(rel) = buscar_bytes(seg, i, clave) {
        let p = i + rel;
        let tras = p + clave.len();
        if tras < seg.len() && !matches!(seg[tras], b' ' | b'\t' | b'\r' | b'\n') {
            i = p + 1;
            continue;
        }
        let mut j = tras;
        while j < seg.len() && matches!(seg[j], b' ' | b'\t' | b'\r' | b'\n') {
            j += 1;
        }
        if let Some((n, _)) = leer_entero(seg, j) {
            if n >= 0 {
                return Some(n as usize);
            }
        }
        i = p + 1;
    }
    None
}

/// Busca /Root (y /Info, /Encrypt, /ID y /Size) en los trailers del
/// archivo, del último al primero: el último trailer con /Root es el
/// vigente (en archivos con actualizaciones incrementales el último
/// trailer puede venir sin /Root, como el 017, cuyo trailer final es
/// solo <</Size 175>>).
pub(crate) fn buscar_raiz(bytes: &[u8]) -> Option<RaizPdf> {
    let mut posiciones: Vec<usize> = Vec::new();
    let mut i = 0;
    while let Some(p) = buscar_bytes(bytes, i, b"trailer") {
        let antes_ok = p == 0 || matches!(bytes[p - 1], b' ' | b'\t' | b'\r' | b'\n');
        let despues_ok =
            p + 7 >= bytes.len() || matches!(bytes[p + 7], b' ' | b'\t' | b'\r' | b'\n');
        if antes_ok && despues_ok {
            posiciones.push(p);
        }
        i = p + 7;
    }
    for &p in posiciones.iter().rev() {
        let fin = (p + 4096).min(bytes.len());
        let seg = &bytes[p..fin];
        let Some(root) = buscar_referencia(seg, b"/Root") else {
            continue;
        };
        let info = buscar_referencia(seg, b"/Info");
        let encrypt = buscar_referencia(seg, b"/Encrypt");
        let id = {
            let mut out = None;
            if let Some(rel) = buscar_bytes(seg, 0, b"/ID") {
                let mut j = rel + 3;
                while j < seg.len() && matches!(seg[j], b' ' | b'\t' | b'\r' | b'\n') {
                    j += 1;
                }
                if j < seg.len() && seg[j] == b'[' {
                    if let Some(fin) = buscar_bytes(seg, j, b"]") {
                        out = Some(seg[j..=fin].to_vec());
                    }
                }
            }
            out
        };
        let size = buscar_entero_clave(seg, b"/Size");
        return Some(RaizPdf {
            root,
            info,
            encrypt,
            id,
            size,
        });
    }
    None
}

/// Último recurso de la reparación (v0.16): si ningún trailer trae
/// /Root, busca el catálogo por su /Type en los objetos escaneados.
/// Devuelve un RaizPdf con ese objeto como raíz (sin /Info, /Encrypt
/// ni /Size: el /Size se deduce del mayor objeto).
pub(crate) fn buscar_catalogo(bytes: &[u8], objetos: &HashMap<u32, (usize, u16)>) -> Option<RaizPdf> {
    let mut numeros: Vec<u32> = objetos.keys().copied().collect();
    numeros.sort_unstable();
    for n in numeros {
        let (off, gen) = objetos[&n];
        // El segmento es solo este objeto (hasta su "endobj"): sin el
        // tope, un "/Type /Catalog" del objeto siguiente podría
        // atribuirle a este la raíz (v0.26).
        let mut fin = (off + 512).min(bytes.len());
        if let Some(p) = buscar_bytes(bytes, off, b"endobj") {
            fin = fin.min(p);
        }
        let seg = &bytes[off..fin];
        let mut i = 0;
        while let Some(p) = buscar_bytes(seg, i, b"/Type") {
            let mut j = p + 5;
            while j < seg.len() && matches!(seg[j], b' ' | b'\t' | b'\r' | b'\n') {
                j += 1;
            }
            if seg[j..].starts_with(b"/Catalog") {
                return Some(RaizPdf {
                    root: (n, gen),
                    info: None,
                    encrypt: None,
                    id: None,
                    size: None,
                });
            }
            i = p + 5;
        }
    }
    None
}

/// Páginas del documento (v0.26, triaje del corpus): lo normal es
/// `Document::get_pages()` de lopdf, pero su iterador exige /Type
/// "Page"/"Pages" en cada nodo y un catálogo que lopdf pueda parsear;
/// algunos archivos omiten /Type (T02-03_001, T02-01_005) o traen
/// basura dentro del dict del catálogo (qpdf 57639) y lopdf devuelve
/// 0 páginas aunque el árbol esté intacto. En ese caso se camina el
/// árbol a mano (catálogo -> /Pages -> /Kids) aceptando como página
/// cualquier hoja con /Contents, /MediaBox o /Resources, sin mirar
/// /Type, y buscando el catálogo por escaneo de bytes si lopdf no lo
/// puede leer. Solo se usa cuando get_pages() sale vacío, así que no
/// cambia nada en los archivos que ya funcionan.
pub(crate) fn paginas_documento(doc: &Document, bytes: &[u8]) -> std::collections::BTreeMap<u32, lopdf::ObjectId> {
    let directas = doc.get_pages();
    if !directas.is_empty() {
        return directas;
    }
    let paginas_ref: Option<lopdf::ObjectId> = doc
        .catalog()
        .ok()
        .and_then(|c| dict_get(c, b"Pages"))
        .and_then(|o| o.as_reference().ok())
        .or_else(|| catalogo_por_escaneo(bytes));
    let mut ids: Vec<lopdf::ObjectId> = Vec::new();
    if let Some(id_paginas) = paginas_ref {
        let objetos = escanear_objetos(bytes);
        let mut visitados = std::collections::HashSet::new();
        caminar_paginas(doc, bytes, &objetos, id_paginas, &mut visitados, 0, &mut ids);
    }
    if ids.is_empty() {
        // Último recurso (v0.29): el árbol de páginas está roto antes
        // de llegar a las páginas (sin catálogo, catálogo sin /Pages,
        // nodo /Pages que falta o /Pages sin /Kids) pero los objetos
        // página existen: se recogen directamente por su /Type (o por
        // /Contents, como la hoja del camino manual). Solo corre cuando
        // el camino normal no dio ninguna página, así que no cambia
        // nada en los archivos que ya funcionan.
        ids = paginas_huerfanas(doc);
    }
    ids.into_iter()
        .enumerate()
        .map(|(i, id)| ((i + 1) as u32, id))
        .collect()
}

/// Páginas huérfanas (v0.29): objetos página que el árbol no alcanza.
/// Un dict es página si trae /Type /Page, o si trae /Contents con
/// /MediaBox o /Resources (la misma regla de hoja del camino manual
/// de la v0.26). Ordenados por número de objeto, que es el orden del
/// documento cuando el árbol no dice otro.
pub(crate) fn paginas_huerfanas(doc: &Document) -> Vec<lopdf::ObjectId> {
    let mut ids: Vec<lopdf::ObjectId> = Vec::new();
    for (id, obj) in doc.objects.iter() {
        let Ok(dict) = obj.as_dict() else {
            continue;
        };
        let es_pagina = dict_get(dict, b"Type")
            .map(nombre_a_str)
            .map(|t| t == "Page")
            .unwrap_or(false)
            || (dict_get(dict, b"Contents").is_some()
                && (dict_get(dict, b"MediaBox").is_some()
                    || dict_get(dict, b"Resources").is_some()));
        if es_pagina {
            ids.push(*id);
        }
    }
    ids
}

/// Referencias /Kids por escaneo de bytes (v0.26): cuando la matriz
/// /Kids no parsea en lopdf porque una entrada está rota (p. ej.
/// "3\xa4\x00\x02\x004 0 R" en qpdf 57639), la matriz entera se
/// pierde; aquí se rescatan las referencias válidas "N G R" que haya
/// entre "[" y "]". Solo corre cuando lopdf ya falló, así que no
/// cambia nada en los archivos que funcionan. Una referencia solo se
/// acepta si empieza tras un delimitador y sus tres piezas van
/// separadas solo por blancos: así la entrada rota no se reinterpreta
/// como otra referencia (el "4" de "3\xa4...\x004 0 R" viene tras un
/// byte basura y se descarta).
pub(crate) fn kids_por_escaneo(
    bytes: &[u8],
    objetos: &HashMap<u32, (usize, u16)>,
    id_nodo: lopdf::ObjectId,
) -> Vec<lopdf::ObjectId> {
    let Some((off, _)) = objetos.get(&id_nodo.0) else {
        return Vec::new();
    };
    let mut fin = (*off + 8192).min(bytes.len());
    if let Some(p) = buscar_bytes(bytes, *off, b"endobj") {
        fin = fin.min(p);
    }
    let seg = &bytes[*off..fin];
    let Some(pk) = buscar_bytes(seg, 0, b"/Kids") else {
        return Vec::new();
    };
    let Some(corchete) = buscar_bytes(seg, pk, b"[") else {
        return Vec::new();
    };
    let cierre = buscar_bytes(seg, corchete, b"]").unwrap_or(seg.len());
    let arr = &seg[corchete..cierre];
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < arr.len() {
        if arr[i].is_ascii_digit()
            && (i == 0 || matches!(arr[i - 1], b' ' | b'\t' | b'\r' | b'\n' | b'['))
        {
            if let Some((n, j2)) = leer_entero(arr, i) {
                let mut k = j2;
                while k < arr.len() && matches!(arr[k], b' ' | b'\t' | b'\r' | b'\n') {
                    k += 1;
                }
                if let Some((g, k2)) = leer_entero(arr, k) {
                    let mut l = k2;
                    while l < arr.len() && matches!(arr[l], b' ' | b'\t' | b'\r' | b'\n') {
                        l += 1;
                    }
                    if l < arr.len()
                        && arr[l] == b'R'
                        && n >= 0
                        && n <= u32::MAX as i64
                        && g >= 0
                        && g <= 65535
                    {
                        out.push((n as u32, g as u16));
                        i = l + 1;
                        continue;
                    }
                }
                i = j2;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Catálogo por escaneo de bytes (v0.26): el objeto cuyo dict trae
/// "/Pages N G R" y no trae "/Kids" es el catálogo (el nodo /Pages
/// trae /Kids; el catálogo, no). Devuelve el id del nodo /Pages.
/// Solo se usa cuando lopdf no puede leer el catálogo.
pub(crate) fn catalogo_por_escaneo(bytes: &[u8]) -> Option<lopdf::ObjectId> {
    let objetos = escanear_objetos(bytes);
    let mut nums: Vec<u32> = objetos.keys().copied().collect();
    nums.sort_unstable();
    for n in nums {
        let (off, _gen) = objetos[&n];
        // El segmento es solo este objeto (hasta su "endobj"): sin el
        // tope, un "/Kids" del objeto siguiente contaminaría la
        // comprobación de abajo.
        let mut fin = (off + 512).min(bytes.len());
        if let Some(p) = buscar_bytes(bytes, off, b"endobj") {
            fin = fin.min(p);
        }
        let seg = &bytes[off..fin];
        let mut desde = 0usize;
        while let Some(p) = buscar_bytes(seg, desde, b"/Pages") {
            let mut j = p + 6;
            while j < seg.len() && matches!(seg[j], b' ' | b'\t' | b'\r' | b'\n') {
                j += 1;
            }
            let Some((num, j2)) = leer_entero(seg, j) else {
                desde = p + 1;
                continue;
            };
            let mut k = j2;
            while k < seg.len() && matches!(seg[k], b' ' | b'\t' | b'\r' | b'\n') {
                k += 1;
            }
            let Some((g, k2)) = leer_entero(seg, k) else {
                desde = p + 1;
                continue;
            };
            let mut l = k2;
            while l < seg.len() && matches!(seg[l], b' ' | b'\t' | b'\r' | b'\n') {
                l += 1;
            }
            if l < seg.len() && seg[l] == b'R' && num >= 0 && num <= u32::MAX as i64 && g >= 0 && g <= 65535 {
                // El nodo /Pages trae /Kids; el catálogo, no.
                if buscar_bytes(seg, 0, b"/Kids").is_none() {
                    return Some((num as u32, g as u16));
                }
            }
            desde = p + 1;
        }
    }
    None
}

/// Recorrido del árbol de páginas sin exigir /Type (v0.26). Una hoja
/// (sin /Kids) con /Contents, /MediaBox o /Resources es una página;
/// una hoja sin nada de eso (página en blanco con todo heredado) se
/// salta: no lleva contenido que convertir. La guarda de visitados
/// y de profundidad protege contra ciclos en un árbol corrupto.
pub(crate) fn caminar_paginas(
    doc: &Document,
    bytes: &[u8],
    objetos: &HashMap<u32, (usize, u16)>,
    id_nodo: lopdf::ObjectId,
    visitados: &mut std::collections::HashSet<lopdf::ObjectId>,
    profundidad: usize,
    out: &mut Vec<lopdf::ObjectId>,
) {
    if profundidad > 64 || !visitados.insert(id_nodo) {
        return;
    }
    // Hijos: por lopdf; si el dict del nodo no parsea por basura
    // dentro (v0.26, qpdf 57639: una entrada rota en /Kids rompe el
    // dict entero en lopdf), por escaneo de bytes.
    let kids: Vec<lopdf::ObjectId> = match doc.get_dictionary(id_nodo) {
        Ok(dict) => match dict_get(dict, b"Kids")
            .and_then(|o| resolver(doc, o))
            .and_then(|o| o.as_array().ok())
        {
            Some(arr) => arr.iter().filter_map(|k| k.as_reference().ok()).collect(),
            None => kids_por_escaneo(bytes, objetos, id_nodo),
        },
        Err(_) => kids_por_escaneo(bytes, objetos, id_nodo),
    };
    if kids.is_empty() {
        // Hoja: página si trae contenido o caja de medios (solo se
        // puede comprobar si el dict parsea).
        if let Ok(dict) = doc.get_dictionary(id_nodo) {
            if dict_get(dict, b"Contents").is_some()
                || dict_get(dict, b"MediaBox").is_some()
                || dict_get(dict, b"Resources").is_some()
            {
                out.push(id_nodo);
            }
        }
        return;
    }
    for id_hijo in kids {
        caminar_paginas(doc, bytes, objetos, id_hijo, visitados, profundidad + 1, out);
    }
}

/// Normaliza la cabecera de un PDF dañado (v0.26, triaje del corpus):
/// la carga estricta ya falló, así que esto solo corre en el camino
/// de reparación; la guarda de contenido (al menos una página con
/// texto legible) sigue aplicando, así que un archivo sin contenido
/// no resucita como un Word vacío. Acepta: basura o blancos antes de
/// la cabecera, cabecera sin guion (`%PDF1.4`), con otro carácter
/// (`%PDF.1.4`), sin "PDF" (`%1.4`) o sin línea de cabecera (el
/// archivo empieza por la línea de comentario binario). Si no hay
/// `%PDF` en los primeros 1024 bytes pero el archivo trae objetos
/// (`N G obj`), se le antepone una cabecera estándar. Devuelve None
/// si no hay nada que parezca un PDF.
pub(crate) fn normalizar_cabecera(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.starts_with(b"%PDF-") {
        return Some(bytes.to_vec());
    }
    let limite = bytes.len().min(1024);
    if let Some(i) = buscar_bytes(bytes, 0, b"%PDF").filter(|p| *p < limite) {
        // Versión tras %PDF: salta separadores y toma X.Y si los hay.
        let mut j = i + 4;
        while j < bytes.len() && matches!(bytes[j], b'-' | b'.' | b' ' | b'\t') {
            j += 1;
        }
        let mut ver = [0u8; 3];
        let mut n = 0usize;
        let mut k = j;
        while k < bytes.len() && n < 3 && (bytes[k].is_ascii_digit() || bytes[k] == b'.') {
            ver[n] = bytes[k];
            n += 1;
            k += 1;
        }
        let version: &[u8] = if n == 3 { &ver } else { b"1.4" };
        // Se descarta todo lo anterior a la cabecera y se reescribe
        // la primera línea como "%PDF-X.Y".
        let nl = buscar_bytes(bytes, i, b"\n")?;
        let mut out = Vec::with_capacity(bytes.len());
        out.extend_from_slice(b"%PDF-");
        out.extend_from_slice(version);
        out.extend_from_slice(&bytes[nl..]);
        return Some(out);
    }
    if buscar_bytes(bytes, 0, b" 0 obj").is_some() {
        let mut out = Vec::with_capacity(bytes.len() + 9);
        out.extend_from_slice(b"%PDF-1.4\n");
        out.extend_from_slice(bytes);
        return Some(out);
    }
    None
}

/// Reparación tolerante completa (v0.16): reconstruye la tabla xref y
/// el trailer desde cero y corrige los /Length de los streams. Cubre
/// los daños que la reparación de generación de la v0.6 no cubre:
/// startxref que apunta a otro sitio, tabla xref con offsets
/// calculados antes de convertir los saltos de línea (LF→CRLF), tabla
/// xref ausente o con /Size 0, trailer sin /Root en la última
/// actualización, y /Length de stream cortos (misma causa raíz: el
/// archivo se reescribió con otros saltos de línea sin actualizar
/// los números). Devuelve (bytes reparados, nº de objetos en la
/// xref reconstruida) o None si no se puede reparar (sin cabecera
/// %PDF-, sin objetos o sin /Root en ningún trailer).
pub(crate) fn reparar_pdf(bytes: &[u8]) -> Option<(Vec<u8>, usize)> {
    // Cabecera tolerante (v0.26, triaje del corpus): sin ella, un
    // archivo con la cabecera dañada se rechazaba antes de intentarlo
    // aunque todo lo demás estuviera intacto (9 archivos del corpus:
    // el documento real qpdf 23172 de 30 páginas y 8 sintéticos de
    // cabecera). Si no hay cabecera reconocible, no se repara.
    let bytes = normalizar_cabecera(bytes)?;
    let bytes = &bytes[..];
    let objetos_previos = escanear_objetos(bytes);
    if objetos_previos.is_empty() {
        return None;
    }
    let parcheados = reparar_longitudes(bytes, &objetos_previos);
    let objetos = escanear_objetos(&parcheados);
    if objetos.is_empty() {
        return None;
    }
    let raiz = match buscar_raiz(&parcheados) {
        Some(r) => r,
        // Último recurso (v0.16): ningún trailer trae /Root; el
        // catálogo se busca por su /Type en los objetos escaneados.
        None => buscar_catalogo(&parcheados, &objetos)?,
    };
    let max_obj = *objetos.keys().max()?;
    let mut size = max_obj as usize + 1;
    // El /Size del trailer vigente puede ser mayor que el mayor objeto
    // directo (objetos dentro de object streams): se respeta, con tope
    // para no escribir una tabla absurda si el /Size viene corrupto.
    if let Some(s) = raiz.size {
        if s > size && s <= 200_000 {
            size = s;
        }
    }
    // Tope de seguridad (v0.26): un número de objeto absurdo (p. ej.
    // 2147483647 en un fuzz) haría la tabla xref de miles de millones
    // de entradas (~43 GB) y mataría el proceso por memoria. Sin la
    // normalización de cabecera ese camino era inalcanzable; con ella
    // hay que acotarlo. Coincide con el tope de /Size: los objetos
    // por encima quedan fuera de la xref reconstruida.
    const MAX_OBJETOS_XREF: usize = 200_000;
    if size > MAX_OBJETOS_XREF {
        size = MAX_OBJETOS_XREF;
    }
    let mut out = parcheados;
    out.push(b'\n');
    let xref_off = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", size).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for n in 1..size {
        match objetos.get(&(n as u32)) {
            Some((off, gen)) => {
                out.extend_from_slice(format!("{:010} {:05} n \n", off, gen).as_bytes());
            }
            None => out.extend_from_slice(b"0000000000 65535 f \n"),
        }
    }
    let mut tr = format!(
        "trailer\n<< /Size {} /Root {} {} R",
        size, raiz.root.0, raiz.root.1
    );
    if let Some((n, g)) = raiz.info {
        tr.push_str(&format!(" /Info {} {} R", n, g));
    }
    if let Some((n, g)) = raiz.encrypt {
        tr.push_str(&format!(" /Encrypt {} {} R", n, g));
    }
    if let Some(id) = &raiz.id {
        tr.push_str(" /ID ");
        tr.push_str(&String::from_utf8_lossy(id));
    }
    tr.push_str(" >>\n");
    out.extend_from_slice(tr.as_bytes());
    out.extend_from_slice(format!("startxref\n{}\n%%EOF\n", xref_off).as_bytes());
    let n_objetos = objetos.len();
    Some((out, n_objetos))
}

pub(crate) fn nombre_a_str(obj: &Object) -> String {
    obj.as_name()
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default()
}

pub(crate) fn dict_get<'a>(dict: &'a Dictionary, clave: &[u8]) -> Option<&'a Object> {
    dict.get(clave).ok()
}


/// Resuelve una referencia a su objeto (o devuelve el objeto mismo).
pub(crate) fn resolver<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a Object> {
    match obj {
        Object::Reference(id) => doc.get_object(*id).ok(),
        otro => Some(otro),
    }
}

#[cfg(test)]
mod pruebas_reparacion {
    use super::*;

    #[test]
    fn buscar_bytes_encuentra() {
        assert_eq!(buscar_bytes(b"abcabc", 0, b"bc"), Some(1));
        assert_eq!(buscar_bytes(b"abcabc", 2, b"bc"), Some(4));
        assert_eq!(buscar_bytes(b"abc", 0, b"zz"), None);
    }

    #[test]
    fn leer_entero_lee_numero_y_negativo() {
        assert_eq!(leer_entero(b"123 abc", 0), Some((123, 3)));
        assert_eq!(leer_entero(b"-45", 0), Some((-45, 3)));
        assert_eq!(leer_entero(b"abc", 0), None);
    }

    #[test]
    fn reparar_xref_generacion_limita_gen() {
        let bytes = b"header\nxref\n0000000000 99999 n \ntrailer\n".to_vec();
        let out = reparar_xref_generacion(&bytes);
        assert!(out.windows(5).any(|w| w == b"65535"));
        assert!(!out.windows(5).any(|w| w == b"99999"));
    }

    #[test]
    fn reparar_xref_generacion_sin_xref_no_toca() {
        let bytes = b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\n".to_vec();
        assert_eq!(reparar_xref_generacion(&bytes), bytes);
    }

    #[test]
    fn escanear_objetos_encuentra_objetos() {
        let bytes = b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\n2 0 obj\n<<>>\nendobj\n";
        let objs = escanear_objetos(bytes);
        assert!(objs.contains_key(&1));
        assert!(objs.contains_key(&2));
    }

    #[test]
    fn normalizar_cabecera_ya_buena_y_con_basura() {
        let bueno = b"%PDF-1.7\n1 0 obj\n";
        assert_eq!(normalizar_cabecera(bueno), Some(bueno.to_vec()));
        let sucio = b"basura\n%PDF-1.5\n1 0 obj\n";
        let out = normalizar_cabecera(sucio).expect("debe normalizar");
        assert!(out.starts_with(b"%PDF-1.5\n"));
        assert_eq!(normalizar_cabecera(b"sin cabecera ni objetos"), None);
    }
}

// ---- movido desde src/pdf_entrada.rs (v0.41, punto 5) ----
/// Stream de contenido huérfano (v0.28): exactamente un stream del
/// documento que no es /Contents de ninguna página, no es imagen ni
/// formulario (/Subtype) ni tiene /Length1, y cuyo contenido
/// descomprimido trae BT y un operador de texto (Tj/TJ).
pub(crate) fn stream_contenido_huerfano(doc: &Document) -> Option<lopdf::ObjectId> {
    // Streams ya referenciados como /Contents por alguna página.
    let mut referenciados: std::collections::HashSet<lopdf::ObjectId> =
        std::collections::HashSet::new();
    for obj in doc.objects.values() {
        let d = match obj {
            Object::Dictionary(d) => Some(d),
            Object::Stream(s) => Some(&s.dict),
            _ => None,
        };
        let Some(d) = d else { continue };
        if let Some(c) = dict_get(d, b"Contents") {
            let mut streams: Vec<lopdf::ObjectId> = Vec::new();
            recolectar_streams_contents(doc, c, &mut streams, 0);
            referenciados.extend(streams);
        }
    }
    let mut candidatos: Vec<lopdf::ObjectId> = Vec::new();
    for (id, obj) in doc.objects.iter() {
        if referenciados.contains(id) {
            continue;
        }
        let Ok(stream) = obj.as_stream() else {
            continue;
        };
        if dict_get(&stream.dict, b"Subtype").is_some()
            || dict_get(&stream.dict, b"Length1").is_some()
        {
            continue;
        }
        let datos = descomprimir_stream(stream);
        if datos.is_empty() {
            continue;
        }
        let texto = String::from_utf8_lossy(&datos);
        if texto.contains("BT") && (texto.contains("Tj") || texto.contains("TJ")) {
            candidatos.push(*id);
        }
    }
    if candidatos.len() == 1 {
        candidatos.into_iter().next()
    } else {
        None
    }
}

/// Reconstruye el objeto página que falta (v0.29): el árbol lo
/// referencia en /Kids pero el objeto no está en el archivo
/// (T02-03_006: la página 2 no existe, pero su stream de contenido
/// y sus recursos sí). Se crea el dict página en el id que /Kids
/// referencia (o en max+1 si no hay referencia colgando), con
/// /MediaBox Carta por defecto (el que usa un visor cuando falta) y
/// los recursos del archivo. Solo actúa cuando no hay ninguna página,
/// hay exactamente un stream huérfano con texto (criterio v0.28) y
/// hay un dict de recursos: no inventa contenido, solo el marco que
/// falta para leer el que ya existe. No toca fuentes ni el reintento
/// de reparación.
pub(crate) fn inyectar_pagina_huerfana(doc: &mut Document) {
    // Guarda: si ya hay páginas (p. ej. una inyección anterior), no
    // se hace nada. Los bytes van vacíos: los escaneos de bytes no
    // hacen falta porque los dicts inyectados parsean en lopdf.
    if !paginas_documento(doc, &[]).is_empty() {
        return;
    }
    let Some(id_stream) = stream_contenido_huerfano(doc) else {
        return;
    };
    // Dict de recursos: el primer dict (por nº de objeto) con /Font.
    let mut id_recursos: Option<lopdf::ObjectId> = None;
    for (id, obj) in doc.objects.iter() {
        let Ok(dict) = obj.as_dict() else {
            continue;
        };
        if dict_get(dict, b"Font").is_some() {
            id_recursos = Some(*id);
            break;
        }
    }
    let Some(id_recursos) = id_recursos else {
        return;
    };
    // Referencia colgando de /Kids: el id de página que el árbol
    // esperaba, y su nodo padre. Si no hay ninguna, max+1.
    let mut id_pagina: Option<lopdf::ObjectId> = None;
    let mut id_padre: Option<lopdf::ObjectId> = None;
    for (id, obj) in doc.objects.iter() {
        let Ok(dict) = obj.as_dict() else {
            continue;
        };
        let Some(kids) = dict_get(dict, b"Kids")
            .and_then(|o| resolver(doc, o))
            .and_then(|o| o.as_array().ok())
        else {
            continue;
        };
        for k in kids {
            if let Ok(ref_id) = k.as_reference() {
                if doc.get_object(ref_id).is_err() {
                    id_pagina = Some(ref_id);
                    id_padre = Some(*id);
                    break;
                }
            }
        }
        if id_pagina.is_some() {
            break;
        }
    }
    let id_pagina = match id_pagina {
        Some(id) => id,
        None => {
            let max = doc.objects.keys().map(|(n, _)| *n).max().unwrap_or(0);
            (max + 1, 0)
        }
    };
    // Nodo /Pages padre: el que tenía la referencia colgando; si no
    // hay, cualquier dict /Type /Pages; si tampoco, sin padre (la
    // página lleva /MediaBox y /Resources directos).
    let id_padre = id_padre.or_else(|| {
        doc.objects.iter().find_map(|(id, obj)| {
            let dict = obj.as_dict().ok()?;
            let tipo = dict_get(dict, b"Type").map(nombre_a_str).unwrap_or_default();
            if tipo == "Pages" {
                Some(*id)
            } else {
                None
            }
        })
    });
    let mut d = Dictionary::new();
    d.set(b"Type", Object::Name(b"Page".to_vec()));
    if let Some(p) = id_padre {
        d.set(b"Parent", Object::Reference(p));
    }
    d.set(
        b"MediaBox",
        Object::Array(vec![
            Object::Integer(0),
            Object::Integer(0),
            Object::Integer(612),
            Object::Integer(792),
        ]),
    );
    d.set(b"Resources", Object::Reference(id_recursos));
    d.set(b"Contents", Object::Reference(id_stream));
    doc.objects.insert(id_pagina, Object::Dictionary(d));
}

/// Recolecta los ids de stream de un /Contents, que puede ser: una
/// referencia directa a un stream, un array en línea de referencias,
/// una referencia a un array, o arrays mixtos (elementos que a su vez
/// son referencias a arrays). La profundidad evita bucles si un array
/// se referencia a sí mismo. Un stream directo dentro del array no
/// puede existir en un PDF ya parseado (los streams siempre son
/// objetos indirectos), así que ese caso no se recoge.
pub(crate) fn recolectar_streams_contents(
    doc: &Document,
    obj: &Object,
    streams: &mut Vec<lopdf::ObjectId>,
    profundidad: usize,
) {
    if profundidad > 4 {
        return;
    }
    match obj {
        Object::Reference(id) => {
            if let Ok(resuelto) = doc.get_object(*id) {
                match resuelto {
                    Object::Stream(_) => streams.push(*id),
                    Object::Array(_) => {
                        recolectar_streams_contents(doc, resuelto, streams, profundidad + 1)
                    }
                    _ => {}
                }
            }
        }
        Object::Array(arr) => {
            for elem in arr {
                recolectar_streams_contents(doc, elem, streams, profundidad + 1);
            }
        }
        _ => {}
    }
}
