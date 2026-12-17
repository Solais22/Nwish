//! Pdf entrada texto (v0.41, punto 5).
//!
//! Código movido sin cambios desde src/pdf_entrada.rs; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use lopdf::{Document, Object};
use crate::pdf_entrada::ClaseArtefacto;
use crate::pdf_entrada_color::EspacioColorResuelto;
use crate::pdf_entrada_filtros::descomprimir_stream;
use crate::pdf_reparacion::{dict_get, nombre_a_str, resolver};
use std::collections::HashMap;

/// Información de una fuente para decodificar sus códigos.
#[derive(Debug, Clone)]
pub(crate) struct InfoFuente {
    pub(crate) es_cid: bool,
    /// Mapa ToUnicode: CID -> texto Unicode.
    pub(crate) to_unicode: HashMap<u16, String>,
    /// Diferencias de codificación: código -> nombre de glifo (fuentes simples).
    pub(crate) diferencias: HashMap<u8, String>,
    /// Codificación base de fuente simple.
    pub(crate) codificacion_base: Codificacion,
    /// Anchos por código (fuente simple) o por CID (fuente CID), en milésimas de em.
    pub(crate) anchos: HashMap<u16, f32>,
    pub(crate) ancho_defecto: f32,
    pub(crate) negrita: bool,
    pub(crate) cursiva: bool,
    /// StemV del descriptor de la fuente (grosor dominante del trazo),
    /// si el PDF lo trae. Sirve para detectar la negrita sintética.
    pub(crate) stem_v: Option<f32>,
    /// Familia de la fuente (p. ej. "Montserrat"), derivada del BaseFont.
    pub(crate) familia: String,
    /// Familia tal como viene en el PDF, antes de mapearla a su gemela
    /// métrica (p. ej. "Arimo" o "ArialMT"). Sirve para anotar en el
    /// reporte qué fuentes se reescribieron.
    pub(crate) familia_original: String,
    /// Modo de escritura vertical (v0.17, Paquete D): /WMode 1 de la
    /// fuente CID. 0 = horizontal (lo normal), 1 = vertical: los
    /// glifos avanzan de arriba abajo en una columna.
    pub(crate) wmode: u8,
    /// Anchos verticales /W2 de una fuente CID con WMode 1: código ->
    /// (avance vertical w1y, desplazamiento v1x, desplazamiento v1y),
    /// en milésimas de em. Sin /W2 valen los del estándar:
    /// w1y = 1000, v1x = -ancho/2, v1y = 880.
    pub(crate) anchos_verticales: HashMap<u16, (f32, f32, f32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Codificacion {
    WinAnsi,
    MacRoman,
}

impl InfoFuente {
    /// Ancho de un código en milésimas de em.
    pub(crate) fn ancho(&self, codigo: u16) -> f32 {
        self.anchos
            .get(&codigo)
            .copied()
            .unwrap_or(self.ancho_defecto)
    }

    /// Métricas verticales de un código (WMode 1, v0.17): (avance
    /// vertical w1y, desplazamiento v1x, desplazamiento v1y), en
    /// milésimas de em. Sin /W2 valen los del estándar: el glifo
    /// avanza un em hacia abajo y su origen se desplaza a la parte
    /// superior del cuadro em, centrado horizontalmente.
    pub(crate) fn metricas_verticales(&self, codigo: u16) -> (f32, f32, f32) {
        if let Some(&(w1y, v1x, v1y)) = self.anchos_verticales.get(&codigo) {
            (w1y, v1x, v1y)
        } else {
            (1000.0, -self.ancho(codigo) / 2.0, 880.0)
        }
    }

    /// Decodifica un código a texto. Devuelve None si no se puede mapear.
    /// El mapa ToUnicode (si existe) manda sobre la codificación: las
    /// fuentes TrueType subsetteadas (p. ej. las de LibreOffice) traen
    /// códigos 0-15 que solo el ToUnicode sabe leer.
    pub(crate) fn decodificar(&self, codigo: u16) -> Option<String> {        if let Some(s) = self.to_unicode.get(&codigo) {
            return Some(s.clone());
        }
        if self.es_cid {
            return None;
        }
        let b = codigo as u8;
        if let Some(nombre) = self.diferencias.get(&b) {
            if let Some(c) = nombre_glifo_a_char(nombre) {
                return Some(c.to_string());
            }
            return None;
        }
        if let Some(c) = glifo_simbolo(&self.familia_original, b) {
            return Some(c.to_string());
        }
        Some(cp1252_o_macroman(b, self.codificacion_base).to_string())
    }
}

/// (v0.61, R20) Glifo de una fuente de símbolos/dingbats sin
/// ToUnicode ni Differences: el código no es texto CP1252 sino el
/// índice del glifo en la tabla publicada de esa fuente. Sin esta
/// traducción el ✓ de bbding sale como `"` (código 34 = comilla en
/// CP1252). Solo se cubren los glifos verificados contra la tabla
/// publicada de la fuente (bbding, doc. del paquete: `!` =
/// \Checkmark, `"` = \CheckmarkBold); el resto cae a CP1252.
pub(crate) fn glifo_simbolo(familia_original: &str, codigo: u8) -> Option<char> {
    // Quita el prefijo de subconjunto («QSUGRR+bbding» -> «bbding»).
    let nombre = familia_original.rsplit('+').next().unwrap_or(familia_original);
    match nombre.to_ascii_lowercase().as_str() {
        "bbding" => match codigo {
            33 => Some('✓'), // U+2713 CHECK MARK (\Checkmark)
            34 => Some('✔'), // U+2714 HEAVY CHECK MARK (\CheckmarkBold)
            _ => None,
        },
        _ => None,
    }
}

/// Un byte según WinAnsi (CP1252) o MacRoman a char.
pub(crate) fn cp1252_o_macroman(b: u8, cod: Codificacion) -> char {
    if cod == Codificacion::MacRoman {
        return macroman_a_char(b);
    }
    // CP1252: 0x80-0x9F tienen asignaciones propias; el resto es Latin-1.
    match b {
        0x80 => '€',
        0x82 => '‚',
        0x83 => 'ƒ',
        0x84 => '„',
        0x85 => '…',
        0x86 => '†',
        0x87 => '‡',
        0x88 => 'ˆ',
        0x89 => '‰',
        0x8A => 'Š',
        0x8B => '‹',
        0x8C => 'Œ',
        0x8E => 'Ž',
        0x91 => '‘',
        0x92 => '’',
        0x93 => '“',
        0x94 => '”',
        0x95 => '•',
        0x96 => '–',
        0x97 => '—',
        0x98 => '˜',
        0x99 => '™',
        0x9A => 'š',
        0x9B => '›',
        0x9C => 'œ',
        0x9E => 'ž',
        0x9F => 'Ÿ',
        0x81 | 0x8D | 0x8F | 0x90 | 0x9D => '\u{FFFD}',
        _ => b as char,
    }
}

/// MacRoman a char (solo los bytes que difieren de Latin-1).
pub(crate) fn macroman_a_char(b: u8) -> char {
    match b {
        0x80 => 'Ä',
        0x81 => 'Å',
        0x82 => 'Ç',
        0x83 => 'É',
        0x84 => 'Ñ',
        0x85 => 'Ö',
        0x86 => 'Ü',
        0x87 => 'á',
        0x88 => 'à',
        0x89 => 'â',
        0x8A => 'ä',
        0x8B => 'ã',
        0x8C => 'å',
        0x8D => 'ç',
        0x8E => 'é',
        0x8F => 'è',
        0x90 => 'ê',
        0x91 => 'ë',
        0x92 => 'í',
        0x93 => 'ì',
        0x94 => 'î',
        0x95 => 'ï',
        0x96 => 'ñ',
        0x97 => 'ó',
        0x98 => 'ò',
        0x99 => 'ô',
        0x9A => 'ö',
        0x9B => 'õ',
        0x9C => 'ú',
        0x9D => 'ù',
        0x9E => 'û',
        0x9F => 'ü',
        0xA0 => '†',
        0xA1 => '°',
        0xA2 => '¢',
        0xA3 => '£',
        0xA4 => '§',
        0xA5 => '•',
        0xA6 => '¶',
        0xA7 => 'ß',
        0xA8 => '®',
        0xA9 => '©',
        0xAA => '™',
        0xAB => '´',
        0xAC => '¨',
        0xAD => '≠',
        0xAE => 'Æ',
        0xAF => 'Ø',
        0xB0 => '∞',
        0xB1 => '±',
        0xB2 => '≤',
        0xB3 => '≥',
        0xB4 => '¥',
        0xB5 => 'µ',
        0xB6 => '∂',
        0xB7 => '∑',
        0xB8 => '∏',
        0xB9 => 'π',
        0xBA => '∫',
        0xBB => 'ª',
        0xBC => 'º',
        0xBD => 'Ω',
        0xBE => 'æ',
        0xBF => 'ø',
        0xC0 => '¿',
        0xC1 => '¡',
        0xC2 => '¬',
        0xC3 => '√',
        0xC4 => 'ƒ',
        0xC5 => '≈',
        0xC6 => '∆',
        0xC7 => '«',
        0xC8 => '»',
        0xC9 => '…',
        0xCA => ' ',
        0xCB => 'À',
        0xCC => 'Ã',
        0xCD => 'Õ',
        0xCE => 'Œ',
        0xCF => 'œ',
        0xD0 => '–',
        0xD1 => '—',
        0xD2 => '“',
        0xD3 => '”',
        0xD4 => '‘',
        0xD5 => '’',
        0xD6 => '÷',
        0xD7 => '◊',
        0xD8 => 'ÿ',
        0xD9 => 'Ÿ',
        0xDA => '⁄',
        0xDB => '€',
        0xDC => '‹',
        0xDD => '›',
        0xDE => 'ﬁ',
        0xDF => 'ﬂ',
        0xE0 => '‡',
        0xE1 => '·',
        0xE2 => '‚',
        0xE3 => '„',
        0xE4 => '‰',
        0xE5 => 'Â',
        0xE6 => 'Ê',
        0xE7 => 'Á',
        0xE8 => 'Ë',
        0xE9 => 'È',
        0xEA => 'Í',
        0xEB => 'Î',
        0xEC => 'Ï',
        0xED => 'Ì',
        0xEE => 'Ó',
        0xEF => 'Ô',
        0xF0 => '',
        0xF1 => 'Ò',
        0xF2 => 'Ú',
        0xF3 => 'Û',
        0xF4 => 'Ù',
        0xF5 => 'ı',
        0xF6 => 'ˆ',
        0xF7 => '˜',
        0xF8 => '¯',
        0xF9 => '˘',
        0xFA => '˙',
        0xFB => '˚',
        0xFC => '¸',
        0xFD => '˝',
        0xFE => '˛',
        0xFF => 'ˇ',
        _ => b as char,
    }
}

/// Nombre de glifo (Adobe Glyph List, los más comunes) a char.
pub(crate) fn nombre_glifo_a_char(nombre: &str) -> Option<char> {
    let c = match nombre {
        "space" => ' ',
        "fi" => 'ﬁ',
        "fl" => 'ﬂ',
        "ff" => 'ﬀ',
        "ffi" => 'ﬃ',
        "ffl" => 'ﬄ',
        "st" => 'ﬆ',
        "quoteleft" => '‘',
        "quoteright" => '’',
        "quotedblleft" => '“',
        "quotedblright" => '”',
        "quotesingle" => '’',
        "quotedbl" => '"',
        "quote" => '\'',
        "grave" => '`',
        "acute" => '´',
        "endash" => '–',
        "emdash" => '—',
        "hyphen" => '‐',
        "minus" => '−',
        "bullet" => '•',
        "checkmark" => '✓', // U+2713 (v0.61, R20)
        "checkmarkbold" => '✔', // U+2714 HEAVY CHECK MARK (v0.61, R20)
        "Euro" => '€',
        "Sterling" => '£',
        "Yen" => '¥',
        "cent" => '¢',
        "currency" => '¤',
        "aacute" => 'á',
        "agrave" => 'à',
        "acircumflex" => 'â',
        "atilde" => 'ã',
        "adieresis" => 'ä',
        "aring" => 'å',
        "aelig" => 'æ',
        "ccedilla" => 'ç',
        "eacute" => 'é',
        "egrave" => 'è',
        "ecircumflex" => 'ê',
        "edieresis" => 'ë',
        "iacute" => 'í',
        "igrave" => 'ì',
        "icircumflex" => 'î',
        "idieresis" => 'ï',
        "ntilde" => 'ñ',
        "oacute" => 'ó',
        "ograve" => 'ò',
        "ocircumflex" => 'ô',
        "otilde" => 'õ',
        "odieresis" => 'ö',
        "oslash" => 'ø',
        "uacute" => 'ú',
        "ugrave" => 'ù',
        "ucircumflex" => 'û',
        "udieresis" => 'ü',
        "yacute" => 'ý',
        "ydieresis" => 'ÿ',
        "Aacute" => 'Á',
        "Agrave" => 'À',
        "Acircumflex" => 'Â',
        "Atilde" => 'Ã',
        "Adieresis" => 'Ä',
        "Aring" => 'Å',
        "AElig" => 'Æ',
        "Ccedilla" => 'Ç',
        "Eacute" => 'É',
        "Egrave" => 'È',
        "Ecircumflex" => 'Ê',
        "Edieresis" => 'Ë',
        "Iacute" => 'Í',
        "Igrave" => 'Ì',
        "Icircumflex" => 'Î',
        "Idieresis" => 'Ï',
        "Ntilde" => 'Ñ',
        "Oacute" => 'Ó',
        "Ograve" => 'Ò',
        "Ocircumflex" => 'Ô',
        "Otilde" => 'Õ',
        "Odieresis" => 'Ö',
        "Oslash" => 'Ø',
        "Uacute" => 'Ú',
        "Ugrave" => 'Ù',
        "Ucircumflex" => 'Û',
        "Udieresis" => 'Ü',
        "Yacute" => 'Ý',
        "Ydieresis" => 'Ÿ',
        "germandbls" => 'ß',
        "dotlessi" => 'ı',
        "exclamdown" => '¡',
        "questiondown" => '¿',
        // Nombres de glifo de un solo carácter (v0.17): una fuente
        // Type3 (o con /Differences) puede llamar a sus glifos "A",
        // "c", "5"...: el nombre ES el carácter. Sin este caso, el
        // texto de type3font_text.pdf salía todo como � ("Account
        // Balance Summary" tiene sus glifos nombrados así).
        // También los nombres estándar uniXXXX / uXXXX (p. ej.
        // uni0041 = 'A', u00E9 = 'é').
        _ => {
            let mut chars = nombre.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                return Some(c);
            }
            let hex = nombre
                .strip_prefix("uni")
                .or_else(|| nombre.strip_prefix('u'));
            if let Some(h) = hex {
                if (4..=6).contains(&h.len()) {
                    if let Ok(n) = u32::from_str_radix(h, 16) {
                        if let Some(c) = char::from_u32(n) {
                            return Some(c);
                        }
                    }
                }
            }
            return None;
        }
    };
    Some(c)
}

// ---------------------------------------------------------------------------
// CMap ToUnicode
// ---------------------------------------------------------------------------

/// Decodifica una cadena hexadecimal a bytes.
pub(crate) fn hex_a_bytes(hex: &str) -> Vec<u8> {
    let limpio: String = hex.chars().filter(|c| !c.is_whitespace()).collect();
    let mut out = Vec::new();
    let mut it = limpio.as_bytes().chunks(2);
    for par in it.by_ref() {
        if par.len() == 2 {
            if let Ok(b) = u8::from_str_radix(std::str::from_utf8(par).unwrap_or(""), 16) {
                out.push(b);
            }
        }
    }
    out
}

/// Decodifica bytes UTF-16BE a String.
pub(crate) fn utf16be_a_string(bytes: &[u8]) -> String {
    let mut unidades = Vec::new();
    let mut i = 0;
    while i + 1 < bytes.len() {
        unidades.push(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
        i += 2;
    }
    String::from_utf16_lossy(&unidades)
}

/// Extrae las asignaciones de un CMap ToUnicode (bfchar y bfrange).
/// Parser por tokens, no por líneas (v0.17): un CMap puede escribir
/// varios pares en una sola línea (`habibi-oneline-cmap.pdf` pone los
/// 6 pares de `beginbfchar` en una línea) y un destino vacío `<>` es
/// un par válido (la fuente DWGDXP de habibi mapea 5 códigos a `<>`:
/// el parser por líneas descartaba esos pares porque la línea no
/// tenía 2 hexes no vacíos, y esos 5 códigos salían como �). Con
/// tokens, cada `<hex>` es un grupo y los pares se forman en orden,
/// con `<>` como cadena vacía.
pub(crate) fn parsear_to_unicode(contenido: &[u8]) -> HashMap<u16, String> {
    let texto = String::from_utf8_lossy(contenido);
    let mut mapa = HashMap::new();
    // Tokeniza una sección en grupos <hex> y corchetes [ ], saltando
    // comentarios %... (un comentario podría traer < o > sueltos).
    fn tokens(seccion: &str) -> Vec<TokenCmap> {
        let mut out = Vec::new();
        let bytes = seccion.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'%' => {
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                }
                b'<' => {
                    if let Some(j) = seccion[i + 1..].find('>') {
                        out.push(TokenCmap::Grupo(seccion[i + 1..i + 1 + j].to_string()));
                        i += j + 2;
                    } else {
                        break;
                    }
                }
                b'[' => {
                    out.push(TokenCmap::Abre);
                    i += 1;
                }
                b']' => {
                    out.push(TokenCmap::Cierra);
                    i += 1;
                }
                _ => i += 1,
            }
        }
        out
    }
    // beginbfchar ... endbfchar : pares <SRC> <DST> (DST puede ser <>).
    for seccion in extraer_secciones(&texto, "beginbfchar", "endbfchar") {
        let toks = tokens(seccion);
        let mut i = 0usize;
        while i + 1 < toks.len() {
            if let (TokenCmap::Grupo(src), TokenCmap::Grupo(dst)) =
                (&toks[i], &toks[i + 1])
            {
                if let Some(cid) = codigo_desde_bytes(&hex_a_bytes(src)) {
                    mapa.insert(cid, utf16be_a_string(&hex_a_bytes(dst)));
                }
                i += 2;
            } else {
                i += 1;
            }
        }
    }
    // beginbfrange ... endbfrange : <SRC1> <SRC2> <DST>  o
    // <SRC1> <SRC2> [<D1> <D2> ...]. La lista trae tantos destinos
    // como códigos cubre el rango (fin - inicio + 1).
    for seccion in extraer_secciones(&texto, "beginbfrange", "endbfrange") {
        let toks = tokens(seccion);
        let mut i = 0usize;
        while i + 2 < toks.len() {
            let (inicio, fin) = match (&toks[i], &toks[i + 1]) {
                (TokenCmap::Grupo(a), TokenCmap::Grupo(b)) => (
                    codigo_desde_bytes(&hex_a_bytes(a)),
                    codigo_desde_bytes(&hex_a_bytes(b)),
                ),
                _ => (None, None),
            };
            let (inicio, fin) = match (inicio, fin) {
                (Some(a), Some(b)) => (a, b),
                _ => {
                    i += 1;
                    continue;
                }
            };
            if i + 2 < toks.len() && toks[i + 2] == TokenCmap::Abre {
                // Forma con lista.
                let mut j = i + 3;
                let mut cid = inicio;
                while j < toks.len() && toks[j] != TokenCmap::Cierra {
                    if let TokenCmap::Grupo(d) = &toks[j] {
                        if cid <= fin {
                            mapa.insert(cid, utf16be_a_string(&hex_a_bytes(d)));
                            cid = cid.saturating_add(1);
                        }
                    }
                    j += 1;
                }
                i = j + 1;
            } else if let TokenCmap::Grupo(dst) = &toks[i + 2] {
                // dst es un código UTF-16BE que crece de 1 en 1.
                // Rango inclusivo (`..=`): con fin == 0xFFFF el
                // bucle antiguo (`while cid <= fin` con
                // saturating_add) no terminaba nunca.
                if let Some(dst0) = codigo_desde_bytes(&hex_a_bytes(dst)) {
                    for cid in inicio..=fin {
                        let uni = dst0.saturating_add(cid - inicio);
                        let bytes = uni.to_be_bytes();
                        mapa.insert(cid, utf16be_a_string(&bytes));
                    }
                }
                i += 3;
            } else {
                i += 1;
            }
        }
    }
    mapa
}

/// Un token de CMap: un grupo <hex> o un corchete de lista.
#[derive(Debug, PartialEq)]
pub(crate) enum TokenCmap {
    Grupo(String),
    Abre,
    Cierra,
}

pub(crate) fn extraer_secciones<'a>(texto: &'a str, inicio: &str, fin: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut resto = texto;
    while let Some(i) = resto.find(inicio) {
        let desde = &resto[i + inicio.len()..];
        if let Some(j) = desde.find(fin) {
            out.push(&desde[..j]);
            resto = &desde[j + fin.len()..];
        } else {
            break;
        }
    }
    out
}

pub(crate) fn codigo_desde_bytes(bytes: &[u8]) -> Option<u16> {
    match bytes.len() {
        1 => Some(bytes[0] as u16),
        2 => Some(u16::from_be_bytes([bytes[0], bytes[1]])),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Resolución de fuentes de una página
// ---------------------------------------------------------------------------


/// Texto de una cadena PDF (/Contents, /T, /Title...) ya decodificado
/// (v0.11): UTF-16BE con BOM (FE FF), UTF-16LE con BOM (FF FE), o
/// PDFDocEncoding — que para el texto en español que traen los
/// productores habituales coincide con Latin-1 en el rango que usan
/// (acentos incluidos). Los escapes \( \) \\ ya los resolvió lopdf.
pub(crate) fn cadena_pdf_a_str(obj: &Object) -> String {
    let bytes = match obj.as_str() {
        Ok(b) => b,
        Err(_) => return String::new(),
    };
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        // UTF-16BE.
        let pares: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&pares);
    }
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        let pares: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&pares);
    }
    // PDFDocEncoding ≈ Latin-1 para el rango usado en español.
    bytes.iter().map(|&b| b as char).collect()
}

/// Fecha PDF (\"D:20261202120000-06'00'\") a ISO 8601
/// (\"2026-12-02T12:00:00-06:00\"). Vacía si no se pudo leer.
pub(crate) fn fecha_pdf_a_iso(obj: &Object) -> String {
    let s = cadena_pdf_a_str(obj);
    let t = s.strip_prefix("D:").unwrap_or(&s);
    let digitos: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digitos.len() < 8 {
        return String::new();
    }
    let ano = &digitos[0..4];
    let mes = &digitos[4..6];
    let dia = &digitos[6..8];
    let (hora, min, seg) = if digitos.len() >= 14 {
        (&digitos[8..10], &digitos[10..12], &digitos[12..14])
    } else {
        ("00", "00", "00")
    };
    let resto = &t[digitos.len()..];
    let zona = if resto.starts_with('Z') {
        "Z".to_string()
    } else if resto.len() >= 6 && (resto.starts_with('+') || resto.starts_with('-')) {
        // -06'00' -> -06:00
        let signo = &resto[0..1];
        let hh = &resto[1..3];
        let mm = resto
            .chars()
            .filter(|c| c.is_ascii_digit())
            .skip(2)
            .take(2)
            .collect::<String>();
        format!("{}{}:{}", signo, hh, mm)
    } else {
        String::new()
    };
    format!(
        "{}-{}-{}T{}:{}:{}{}",
        ano, mes, dia, hora, min, seg, zona
    )
}

// ---- movido desde src/pdf_entrada.rs (v0.41, punto 5) ----
/// Familia de una fuente a partir de su BaseFont, sin mapear:
/// "BCDEEE+Montserrat-Bold" -> "Montserrat", "Arial-Bold" -> "Arial",
/// "BCDFEE+Calibri-Light" -> "Calibri Light".
/// Quita el prefijo de subconjunto (6 mayúsculas/dígitos + '+') y el
/// sufijo de estilo tras el primer '-'. El peso sí se conserva cuando
/// es parte de la familia ("-Light" -> " Light", "-Medium" ->
/// " Medium"); "-Bold", "-Italic" y "-Regular" son estilo y se
/// descartan (la negrita y la cursiva van como atributos, no en el
/// nombre; v0.32).
pub(crate) fn familia_sin_mapear(base: &str) -> String {
    let sin_subconjunto = match base.find('+') {
        Some(i)
            if i == 6
                && base[..i]
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) =>
        {
            &base[i + 1..]
        }
        _ => base,
    };
    match sin_subconjunto.find('-') {
        Some(i) => {
            let familia = &sin_subconjunto[..i];
            let resto = sin_subconjunto[i + 1..].to_ascii_lowercase();
            if resto.starts_with("light") {
                format!("{} Light", familia)
            } else if resto.starts_with("medium") {
                format!("{} Medium", familia)
            } else {
                familia.to_string()
            }
        }
        None => sin_subconjunto.to_string(),
    }
}

/// Gemela métrica de una familia: el PDF trae la sustituta que el
/// programa que lo exportó usó en lugar de la fuente del documento
/// original (misma métrica, mismo aspecto); se escribe la del
/// original. Word exporta además sus fuentes con el sufijo "MT" del
/// fabricante (ArialMT -> Arial). Y los nombres PostScript
/// ("TimesNewRomanPS") se traducen a la familia que Word conoce
/// ("Times New Roman"): escribir el nombre PS tal cual hacía que Word
/// sustituyera toda la serif por una sans en negrita (v0.32).
///
/// (v0.42, punto 13) Mapeo a fuentes de Word: el PDF trae fuentes
/// que Word NO tiene (AGaramond, Frutiger...), y Word las sustituye
/// por una serif más ancha — de ahí el alargue de páginas. La tabla
/// de abajo las traduce a fuentes que Word sí trae, por familia y
/// métrica parecida, nunca por el nombre: una serif de cuerpo
/// estrecho va a otra serif estrecha, una sans humanista a otra sans
/// humanista, una monoespaciada a otra monoespaciada. La original se
/// conserva como referencia en `InfoFuente::familia_original` y en el
/// reporte de conversión (`fuentes_mapeadas`, pdf_entrada.rs); aquí
/// solo cambia el nombre que se escribe en el .docx, para cualquier
/// PDF, no solo para el Cosmos. Lo que NO se toca: las fuentes de
/// símbolos (Symbol, ZapfDingbats, Wingdings...) — mapearlas rompería
/// los glifos —, las que Word ya tiene (Calibri, Cambria, Arial,
/// Times New Roman, Courier New...) y los nombres desconocidos sin
/// clasificación clara (p. ej. OpticalBeta): sin saber su familia no
/// se adivina nada y se dejan tal cual.
pub(crate) fn gemela_metrica(familia: &str) -> String {
    // Basura inicial del productor (v0.42): algunos BaseFont traen
    // caracteres que no son del nombre ("EIOALA+|______GillSans" ->
    // "|______GillSans" tras quitar el subconjunto). Se quitan los
    // caracteres iniciales que no son letra ni dígito; un nombre
    // normal empieza por letra y no se toca.
    let limpia = familia.trim_start_matches(|c: char| !c.is_alphanumeric());
    // Peso "Light"/"Medium" (v0.32 lo conserva en el nombre): se
    // aparta antes de buscar en la tabla. "Light" solo se repone
    // cuando el destino tiene esa variante en Word (Calibri Light
    // existe; Garamond Light, no); "Medium" se descarta siempre: el
    // peso medio equivale al regular y Word no trae variantes Medium
    // de ninguno de los destinos.
    let (base, ligera) = match limpia.strip_suffix(" Light") {
        Some(b) if !b.is_empty() => (b, true),
        _ => (limpia, false),
    };
    let base = match base.strip_suffix(" Medium") {
        Some(b) if !b.is_empty() => b,
        _ => base,
    };
    let sin_mt = match base.strip_suffix("MT") {
        Some(resto) if !resto.is_empty() => resto,
        _ => base,
    };
    // Sufijo "PS" de los nombres PostScript (v0.32): solo se quita
    // cuando lo que queda es una familia conocida.
    let sin_ps = match sin_mt.strip_suffix("PS") {
        Some(resto)
            if matches!(
                resto,
                "TimesNewRoman" | "Helvetica" | "Courier" | "Times" | "Arial"
            ) =>
        {
            resto
        }
        _ => sin_mt,
    };
    let destino = match sin_ps {
        "Arimo" => "Arial",
        "Carlito" => "Calibri",
        "Caladea" => "Cambria",
        "Liberation Serif" | "LiberationSerif" => "Times New Roman",
        "Liberation Sans" | "LiberationSans" => "Arial",
        "TimesNewRoman" => "Times New Roman",
        // (v0.42, punto 13) Fuentes del PDF que Word no trae ->
        // fuente de Word de la misma familia y métrica parecida.
        // AGaramond es la Garamond de Adobe: la Garamond de Office
        // es la misma serif de estilo antiguo, de cuerpo estrecho
        // como la original (la clave para que no se alarguen las
        // páginas).
        "AGaramond" => "Garamond",
        // Frutiger es una sans humanista (Adrian Frutiger); Calibri
        // es la sans humanista de Word, de x similar y proporciones
        // parecidas, algo más estrecha.
        "Frutiger" => "Calibri",
        // Helvetica (Neue) es una neogrotesca; Arial es su gemela
        // métrica y la trae Word. Helvetica sola tampoco está en el
        // teléfono: mismo destino.
        "HelveticaNeue" | "Helvetica" => "Arial",
        // Gill Sans es una sans humanista; Gill Sans MT no está en
        // Word móvil, así que va a la humanista de Word.
        "GillSans" => "Calibri",
        // Monoespaciada: Courier New es la mono de Word, compatible
        // en métrica con Courier.
        "Courier" => "Courier New",
        // Times sin apellido: Word no trae "Times" a secas.
        "Times" => "Times New Roman",
        // Clones URW (los trae LibreOffice/Ghostscript y no Word):
        // cada uno a la fuente de Office de la que es clon.
        "Nimbus Sans" => "Arial",
        "Nimbus Roman" => "Times New Roman",
        "Nimbus Mono PS" => "Courier New",
        // (v0.86, R130) Nombres PostScript de los clones URW en
        // LaTeX (NimbusRomNo9L-Regu/-Medi): sin mapear se
        // escribían tal cual y Word/WordCraft sustituían por una
        // sans (Carlito), perdiendo la serif y su métrica.
        "NimbusRomNo9L" => "Times New Roman",
        "NimbusSanL" => "Arial",
        "NimbusMonL" => "Courier New",
        "P052" => "Palatino Linotype",
        "C059" => "Century Schoolbook",
        "URW Bookman" => "Bookman Old Style",
        "URW Gothic" => "Century Gothic",
        // DejaVu (típica de Linux, no de Word): mismo patrón que
        // Liberation, por clasificación.
        "DejaVu Sans" => "Arial",
        "DejaVu Serif" => "Times New Roman",
        "DejaVu Sans Mono" => "Courier New",
        otro => otro,
    };
    if ligera && destino == "Calibri" {
        "Calibri Light".to_string()
    } else {
        destino.to_string()
    }
}

/// Familia de una fuente a partir de su BaseFont, ya mapeada a su
/// gemela métrica: "BCDEEE+Montserrat-Bold" -> "Montserrat",
/// "BCDFEE+ArialMT" -> "Arial", "AAAAAA+Arimo-Regular" -> "Arial",
/// "TimesNewRomanPSMT" -> "Times New Roman" (v0.32),
/// "BCDFEE+Calibri-Light" -> "Calibri Light" (v0.32),
/// "EINONG+AGaramond-Regular" -> "Garamond",
/// "EINONE+Frutiger-Light" -> "Calibri Light",
/// "EIOALA+|______GillSans" -> "Calibri" (v0.42, punto 13).
pub(crate) fn familia_de_basefont(base: &str) -> String {
    gemela_metrica(&familia_sin_mapear(base))
}

/// StemV del descriptor de la fuente (grosor dominante del trazo), si
/// el PDF lo trae. Para Type0 está en el CIDFont descendiente; para
/// fuentes simples, en el propio diccionario.
pub(crate) fn leer_stem_v(doc: &Document, dict: &lopdf::Dictionary) -> Option<f32> {
    let leer_de = |d: &lopdf::Dictionary| -> Option<f32> {
        let obj_fd = dict_get(d, b"FontDescriptor")?;
        let res = resolver(doc, obj_fd)?;
        let dfd = res.as_dict().ok()?;
        let v = dict_get(dfd, b"StemV")?;
        v.as_float().ok()
    };
    if let Some(v) = leer_de(dict) {
        return Some(v);
    }
    // Descendiente CIDFont (Type0).
    if let Some(obj_desc) = dict_get(dict, b"DescendantFonts") {
        if let Some(resuelto) = resolver(doc, obj_desc) {
            if let Ok(arr) = resuelto.as_array() {
                if let Some(primero) = arr.first() {
                    if let Some(res2) = resolver(doc, primero) {
                        if let Ok(d2) = res2.as_dict() {
                            return leer_de(d2);
                        }
                    }
                }
            }
        }
    }
    None
}

/// Marca como negrita las variantes sintéticas de una familia: cuando
/// un PDF trae dos fuentes de la misma familia con distinto StemV, la
/// de trazo más grueso es la versión en negrita sintética (p. ej.
/// Chrome incrusta Arimo-Regular dos veces: una normal y otra con los
/// glifos engrosados y StemV mayor, con el mismo nombre). El nombre no
/// dice "Bold", así que sin esto la negrita se perdería. Solo se marca
/// cuando hay con qué comparar (2+ fuentes de la familia con StemV).
pub(crate) fn marcar_negrita_sintetica(fuentes: &mut HashMap<String, InfoFuente>) {
    let mut min_por_familia: HashMap<String, f32> = HashMap::new();
    let mut conteo: HashMap<String, usize> = HashMap::new();
    for info in fuentes.values() {
        if let Some(sv) = info.stem_v {
            if sv > 0.0 {
                let e = min_por_familia
                    .entry(info.familia.clone())
                    .or_insert(f32::INFINITY);
                *e = e.min(sv);
                *conteo.entry(info.familia.clone()).or_insert(0) += 1;
            }
        }
    }
    for info in fuentes.values_mut() {
        if info.negrita {
            continue;
        }
        if let Some(sv) = info.stem_v {
            if let Some(min) = min_por_familia.get(&info.familia) {
                if conteo.get(&info.familia).copied().unwrap_or(0) >= 2 && sv >= 1.25 * *min {
                    info.negrita = true;
                }
            }
        }
    }
}

/// Fuente por defecto (v0.28): Times-Roman de las 14 base, con sus
/// métricas reales y codificación WinAnsi. Se usa solo cuando la
/// página no trae ninguna fuente (recursos rotos): sin ella el texto
/// se descartaría entero aunque el PDF lo tenga. No se inventa el
/// tamaño: el Tf (o su forma rota) sigue mandando.
pub(crate) fn fuente_por_defecto() -> &'static InfoFuente {
    use std::sync::OnceLock;
    static DEFECTO: OnceLock<InfoFuente> = OnceLock::new();
    DEFECTO.get_or_init(|| {
        let mut anchos: HashMap<u16, f32> = HashMap::new();
        if let Some(tabla) = crate::anchos_base::anchos_base14("Times-Roman") {
            for (i, &w) in tabla.iter().enumerate() {
                anchos.insert(i as u16, w as f32);
            }
        }
        InfoFuente {
            es_cid: false,
            to_unicode: HashMap::new(),
            diferencias: HashMap::new(),
            codificacion_base: Codificacion::WinAnsi,
            anchos,
            ancho_defecto: 1000.0,
            negrita: false,
            cursiva: false,
            stem_v: None,
            familia: "Times New Roman".to_string(),
            familia_original: "Times-Roman".to_string(),
            wmode: 0,
            anchos_verticales: HashMap::new(),
        }
    })
}

/// Resuelve la fuente del texto (v0.28): la de la tabla si existe;
/// si el nombre no está en la tabla pero la página tiene una sola
/// fuente, esa (el productor puso mal la etiqueta); si la página no
/// trae ninguna fuente, la Times-Roman por defecto. Con varias
/// fuentes y un nombre desconocido no se adivina nada. Es función
/// libre sobre el mapa (no método sobre &self) para que el préstamo
/// solo cubra `fuentes` y el resto del intérprete siga siendo mutable
/// en mostrar_texto/mostrar_array.
pub(crate) fn resolver_fuente<'a>(
    fuentes: &'a HashMap<String, InfoFuente>,
    nombre: &str,
) -> Option<&'a InfoFuente> {
    if let Some(info) = fuentes.get(nombre) {
        return Some(info);
    }
    if fuentes.len() == 1 {
        return fuentes.values().next();
    }
    if fuentes.is_empty() {
        return Some(fuente_por_defecto());
    }
    None
}

/// Nombre y peso de una fuente desde su /FontDescriptor (v0.52, W1):
/// (nombre, /FontWeight). El nombre sale de /FontName si lo trae
/// ("AAAAAA+Inter-Bold") y si no de /FontFamily ("Inter"). Los
/// productores que omiten /BaseFont (Type 3 de Skia/Chromium) dejan
/// ahí la familia; sin este respaldo la fuente salía sin nombre.
fn nombre_desde_descriptor(
    doc: &Document,
    dict: &lopdf::Dictionary,
) -> Option<(String, Option<f32>)> {
    let leer_de = |d: &lopdf::Dictionary| -> Option<(String, Option<f32>)> {
        let obj_fd = dict_get(d, b"FontDescriptor")?;
        let res = resolver(doc, obj_fd)?;
        let dfd = res.as_dict().ok()?;
        let nombre = dict_get(dfd, b"FontName")
            .map(nombre_a_str)
            .filter(|n| !n.is_empty())
            .or_else(|| {
                dict_get(dfd, b"FontFamily")
                    .map(cadena_pdf_a_str)
                    .filter(|n| !n.is_empty())
            })?;
        let peso = dict_get(dfd, b"FontWeight").and_then(|v| v.as_float().ok());
        Some((nombre, peso))
    };
    if let Some(n) = leer_de(dict) {
        return Some(n);
    }
    // Descendiente CIDFont (Type0).
    let obj_desc = dict_get(dict, b"DescendantFonts")?;
    let resuelto = resolver(doc, obj_desc)?;
    let arr = resuelto.as_array().ok()?;
    let primero = resolver(doc, arr.first()?)?;
    let d2 = primero.as_dict().ok()?;
    leer_de(d2)
}

pub(crate) fn leer_fuente(doc: &Document, obj_fuente: &Object) -> Option<InfoFuente> {
    let dict = resolver(doc, obj_fuente)?.as_dict().ok()?;
    let subtipo = dict_get(dict, b"Subtype").map(nombre_a_str).unwrap_or_default();
    let mut base = dict_get(dict, b"BaseFont").map(nombre_a_str).unwrap_or_default();
    // (v0.52, W1) Sin /BaseFont (Type 3 de Skia/Chromium): la familia
    // y el peso viven en el /FontDescriptor (/FontName con peso,
    // /FontFamily, /FontWeight). Sin esto la familia salía vacía y el
    // texto heredaba la fuente principal del documento (monoespaciada
    // en este PDF, en vez de Inter Bold).
    let mut peso_descriptor: Option<f32> = None;
    if base.is_empty() {
        if let Some((nombre, peso)) = nombre_desde_descriptor(doc, dict) {
            base = nombre;
            peso_descriptor = peso;
        }
    }
    let negrita = base.contains("Bold") || peso_descriptor.map_or(false, |p| p >= 700.0);
    let cursiva = base.contains("Italic") || base.contains("Oblique");
    let es_cid = subtipo == "Type0";

    let mut info = InfoFuente {
        es_cid,
        to_unicode: HashMap::new(),
        diferencias: HashMap::new(),
        codificacion_base: Codificacion::WinAnsi,
        anchos: HashMap::new(),
        ancho_defecto: 1000.0,
        negrita,
        cursiva,
        stem_v: leer_stem_v(doc, dict),
        familia: familia_de_basefont(&base),
        familia_original: familia_sin_mapear(&base),
        wmode: 0,
        anchos_verticales: HashMap::new(),
    };

    // ToUnicode (el contenido del stream suele venir comprimido con
    // FlateDecode: hay que descomprimirlo antes de parsear el CMap).
    // Si no trae filtro, lopdf devuelve Err y el contenido crudo ya es
    // el CMap: se usa tal cual (v0.12; un CMap sin comprimir dejaba todo
    // el texto sin decodificar).
    if let Some(obj_tu) = dict_get(dict, b"ToUnicode") {
        if let Some(resuelto) = resolver(doc, obj_tu) {
            if let Ok(stream) = resuelto.as_stream() {
                let contenido = descomprimir_stream(stream);
                info.to_unicode = parsear_to_unicode(&contenido);
            }
        }
    }

    if es_cid {
        // DescendantFonts -> CIDFont: /DW y /W
        if let Some(obj_desc) = dict_get(dict, b"DescendantFonts") {
            if let Some(resuelto) = resolver(doc, obj_desc) {
                if let Ok(arr) = resuelto.as_array() {
                    if let Some(primero) = arr.first() {
                        if let Some(res2) = resolver(doc, primero) {
                            if let Ok(d2) = res2.as_dict() {
                                if let Some(dw) = dict_get(d2, b"DW") {
                                    if let Ok(v) = dw.as_float() {
                                        info.ancho_defecto = v;
                                    }
                                }
                                if let Some(obj_w) = dict_get(d2, b"W") {
                                    if let Some(resw) = resolver(doc, obj_w) {
                                        if let Ok(aw) = resw.as_array() {
                                            parsear_anchos_cid(aw, &mut info.anchos);
                                        }
                                    }
                                }
                                // Modo de escritura y anchos verticales
                                // (v0.17, Paquete D): /WMode 1 = texto
                                // vertical (CJK); /W2 trae por código el
                                // avance vertical y el desplazamiento
                                // del origen del glifo.
                                if let Some(wm) = dict_get(d2, b"WMode") {
                                    if let Ok(v) = wm.as_i64() {
                                        info.wmode = v as u8;
                                    }
                                }
                                if let Some(obj_w2) = dict_get(d2, b"W2") {
                                    if let Some(resw) = resolver(doc, obj_w2) {
                                        if let Ok(aw) = resw.as_array() {
                                            parsear_anchos_cid_verticales(
                                                aw,
                                                &mut info.anchos_verticales,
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
    } else {
        // Fuente simple: /Encoding y /Widths
        if let Some(obj_enc) = dict_get(dict, b"Encoding") {
            match obj_enc {
                Object::Name(n) => {
                    let s = String::from_utf8_lossy(n);
                    if s == "MacRomanEncoding" {
                        info.codificacion_base = Codificacion::MacRoman;
                    }
                }
                _ => {
                    if let Some(resuelto) = resolver(doc, obj_enc) {
                        if let Ok(denc) = resuelto.as_dict() {
                            if let Some(base) = dict_get(denc, b"BaseEncoding") {
                                if nombre_a_str(base) == "MacRomanEncoding" {
                                    info.codificacion_base = Codificacion::MacRoman;
                                }
                            }
                            if let Some(obj_dif) = dict_get(denc, b"Differences") {
                                if let Some(resd) = resolver(doc, obj_dif) {
                                    if let Ok(arr) = resd.as_array() {
                                        let mut codigo: u8 = 0;
                                        for item in arr {
                                            match item {
                                                Object::Integer(n) => codigo = *n as u8,
                                                Object::Name(n) => {
                                                    let nombre =
                                                        String::from_utf8_lossy(n).into_owned();
                                                    info.diferencias.insert(codigo, nombre);
                                                    codigo = codigo.wrapping_add(1);
                                                }
                                                _ => {}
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
        // Anchos: /FirstChar + /Widths
        let mut primer = 0u16;
        if let Some(obj_fc) = dict_get(dict, b"FirstChar") {
            if let Ok(v) = obj_fc.as_float() {
                primer = v as u16;
            }
        }
        if let Some(obj_w) = dict_get(dict, b"Widths") {
            if let Some(resw) = resolver(doc, obj_w) {
                if let Ok(aw) = resw.as_array() {
                    for (i, item) in aw.iter().enumerate() {
                        if let Ok(v) = item.as_float() {
                            info.anchos.insert(primer + i as u16, v);
                        }
                    }
                }
            }
        }
        // (v0.52, W1) FontMatrix: los /Widths van en unidades del
        // espacio de glifo, no en milésimas de em. Para Type 3 la
        // matriz suele ser 1/2048 (Skia/Chromium): sin escalar, cada
        // avance salía 2,048× el real, el hueco entre fragmentos
        // salía negativo en todas partes y la regla de espacios por
        // hueco no disparaba ni una vez. El factor es la escala
        // horizontal de la matriz × 1000 (1,0 con la matriz por
        // defecto [0.001 0 0 0.001 0 0] y sin /FontMatrix, así que las
        // fuentes normales no cambian).
        let factor_matriz = dict_get(dict, b"FontMatrix")
            .and_then(|o| resolver(doc, o))
            .and_then(|o| o.as_array().ok())
            .and_then(|a| a.first()?.as_float().ok())
            .filter(|f| f.is_finite() && *f > 0.0)
            .map(|f| f * 1000.0)
            .unwrap_or(1.0);
        if (factor_matriz - 1.0).abs() > 1e-6 {
            for w in info.anchos.values_mut() {
                *w *= factor_matriz;
            }
        }
        // Sin /Widths (o con /Widths incompleto): los 14 tipos estándar de
        // PDF tienen métricas AFM conocidas. Sin ellas cada carácter se
        // medía como 1000 milésimas de em (ancho_defecto), así que un texto
        // como "Ana María López" medía 165 pt y se fusionaba con la
        // columna siguiente al detectar segmentos: las tablas sin bordes
        // salían con las columnas mezcladas. Se completa con la tabla AFM
        // del tipo (los /Widths del PDF, si los hay, mandan: solo se
        // rellenan los códigos que faltan). No se aplica con codificación
        // MacRoman, cuyos códigos 128-255 difieren de WinAnsi.
        let nombre_base = base.split('+').last().unwrap_or(&base);
        if info.codificacion_base != Codificacion::MacRoman {
            if let Some(tabla) = crate::anchos_base::anchos_base14(nombre_base) {
                for (codigo, ancho) in tabla.iter().enumerate() {
                    let codigo = codigo as u16;
                    if *ancho > 0 {
                        info.anchos.entry(codigo).or_insert(*ancho as f32);
                    }
                }
                // Ancho por defecto: media de los imprimibles, para los
                // códigos que ni /Widths ni la tabla cubren.
                let suma: f32 = tabla[32..127].iter().map(|w| *w as f32).sum();
                info.ancho_defecto = suma / 95.0;
            }
        }
    }
    Some(info)
}

/// Parsea el array /W2 de una fuente CID con WMode 1 (v0.17):
/// [c [w1y v1x v1y ...]] o [c1 c2 w1y v1x v1y]. Por código: avance
/// vertical w1y y desplazamiento del origen (v1x, v1y), en milésimas
/// de em. Misma estructura que /W, con tripletes en vez de anchos.
pub(crate) fn parsear_anchos_cid_verticales(
    arr: &[Object],
    anchos: &mut HashMap<u16, (f32, f32, f32)>,
) {
    let mut i = 0;
    while i < arr.len() {
        let codigo = match arr[i].as_float() {
            Ok(v) => v as u16,
            Err(_) => {
                i += 1;
                continue;
            }
        };
        if i + 1 >= arr.len() {
            break;
        }
        match &arr[i + 1] {
            Object::Array(lista) => {
                // Tripletes (w1y, v1x, v1y) por código consecutivo.
                let mut k = 0usize;
                while k + 2 < lista.len() {
                    if let (Ok(w1y), Ok(v1x), Ok(v1y)) = (
                        lista[k].as_float(),
                        lista[k + 1].as_float(),
                        lista[k + 2].as_float(),
                    ) {
                        anchos.insert(codigo + (k / 3) as u16, (w1y, v1x, v1y));
                    }
                    k += 3;
                }
                i += 2;
            }
            _ => {
                // Forma c1 c2 w1y v1x v1y
                if i + 4 < arr.len() {
                    if let (Ok(fin), Ok(w1y), Ok(v1x), Ok(v1y)) = (
                        arr[i + 1].as_float(),
                        arr[i + 2].as_float(),
                        arr[i + 3].as_float(),
                        arr[i + 4].as_float(),
                    ) {
                        for c in codigo..=(fin as u16) {
                            anchos.insert(c, (w1y, v1x, v1y));
                        }
                    }
                    i += 5;
                } else {
                    break;
                }
            }
        }
    }
}

/// Parsea el array /W de una fuente CID: [c [w...]] o [c1 c2 w].
pub(crate) fn parsear_anchos_cid(arr: &[Object], anchos: &mut HashMap<u16, f32>) {
    let mut i = 0;
    while i < arr.len() {
        let codigo = match arr[i].as_float() {
            Ok(v) => v as u16,
            Err(_) => {
                i += 1;
                continue;
            }
        };
        if i + 1 >= arr.len() {
            break;
        }
        match &arr[i + 1] {
            Object::Array(lista) => {
                for (k, item) in lista.iter().enumerate() {
                    if let Ok(v) = item.as_float() {
                        anchos.insert(codigo + k as u16, v);
                    }
                }
                i += 2;
            }
            _ => {
                // Forma c1 c2 w
                if i + 2 < arr.len() {
                    if let (Ok(fin), Ok(w)) =
                        (arr[i + 1].as_float(), arr[i + 2].as_float())
                    {
                        // Rango inclusivo (`..=`): con fin == 65535 el
                        // bucle antiguo no terminaba nunca.
                        for c in codigo..=(fin as u16) {
                            anchos.insert(c, w);
                        }
                    }
                    i += 3;
                } else {
                    break;
                }
            }
        }
    }
}

// ---- movido desde src/pdf_entrada.rs (v0.41, punto 5) ----
#[derive(Debug, Clone)]
pub(crate) enum Token {
    Numero(f32),
    Nombre(String),
    Cadena(Vec<u8>),
    Array(Vec<Token>),
    /// Diccionario con sus entradas (clave, valor): el contenido se
    /// necesita para /MCID en las propiedades de BDC (v0.14, orden de
    /// lectura por estructura) y para /Properties.
    Dict(Vec<(String, Token)>),
    Palabra(String),
}

pub(crate) struct Tokenizador<'a> {
    datos: &'a [u8],
    pos: usize,
    /// Algún token se recortó por la cota de memoria (v0.95,
    /// R150): cadena, arreglo o anidamiento enormes. El
    /// intérprete lo lee y declara la degradación.
    pub(crate) truncado: bool,
    /// Profundidad de arreglos/diccionarios anidados (R150):
    /// `[[[[...` recursaría hasta agotar la pila del proceso.
    profundidad: usize,
}

/// Topes del tokenizador (v0.95, R150): un token legítimo de un
/// content stream es una cadena de una línea o un arreglo TJ de
/// una línea; estos topes quedan órdenes de magnitud por encima.
const MAX_CADENA_TOKEN: usize = 1_048_576;
const MAX_ITEMS_ARREGLO: usize = 262_144;
const MAX_PROFUNDIDAD_TOKEN: usize = 64;

impl<'a> Tokenizador<'a> {
    pub(crate) fn nuevo(datos: &'a [u8]) -> Self {
        Tokenizador { datos, pos: 0, truncado: false, profundidad: 0 }
    }

    /// Posición actual (byte) en el contenido y acceso a los datos
    /// crudos, para el escaneo de imágenes inline BI/ID/EI (v0.18).
    pub(crate) fn posicion(&self) -> usize {
        self.pos
    }
    pub(crate) fn establecer_posicion(&mut self, pos: usize) {
        self.pos = pos.min(self.datos.len());
    }
    pub(crate) fn datos(&self) -> &[u8] {
        self.datos
    }
    /// Salta exactamente un byte de blanco: tras el `ID` de una imagen
    /// inline, el primer byte de datos viene tras un solo blanco.
    pub(crate) fn saltar_un_blanco(&mut self) {
        if self.pos < self.datos.len()
            && matches!(
                self.datos[self.pos],
                0x00 | 0x09 | 0x0A | 0x0C | 0x0D | 0x20
            )
        {
            self.pos += 1;
        }
    }

    fn salta_espacios_y_comentarios(&mut self) {
        loop {
            while self.pos < self.datos.len() && (self.datos[self.pos] as char).is_whitespace() {
                self.pos += 1;
            }
            if self.pos < self.datos.len() && self.datos[self.pos] == b'%' {
                while self.pos < self.datos.len() && self.datos[self.pos] != b'\n' {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    pub(crate) fn siguiente(&mut self) -> Option<Token> {
        self.salta_espacios_y_comentarios();
        if self.pos >= self.datos.len() {
            return None;
        }
        let c = self.datos[self.pos];
        match c {
            b'(' => Some(Token::Cadena(self.leer_cadena_literal())),
            b'<' => {
                if self.pos + 1 < self.datos.len() && self.datos[self.pos + 1] == b'<' {
                    if self.profundidad >= MAX_PROFUNDIDAD_TOKEN {
                        // Cota de memoria (R150): anidamiento
                        // patológico; se consume el `<<` y se
                        // declara, sin recursar más.
                        self.truncado = true;
                        self.pos += 2;
                        return Some(Token::Numero(0.0));
                    }
                    // Diccionario << ... >>: se parsean sus entradas
                    // (v0.14: las propiedades de BDC traen aquí el
                    // /MCID del contenido marcado).
                    self.pos += 2;
                    self.profundidad += 1;
                    let entradas = self.leer_diccionario();
                    self.profundidad -= 1;
                    return Some(Token::Dict(entradas));
                } else {
                    self.pos += 1;
                    let mut hex = Vec::new();
                    while self.pos < self.datos.len() && self.datos[self.pos] != b'>' {
                        let ch = self.datos[self.pos];
                        if !(ch as char).is_whitespace() {
                            // Cota de memoria (R150): se consume
                            // el resto sin almacenarlo.
                            if hex.len() < 2 * MAX_CADENA_TOKEN {
                                hex.push(ch);
                            } else {
                                self.truncado = true;
                            }
                        }
                        self.pos += 1;
                    }
                    self.pos += 1; // '>'
                    if hex.len() % 2 == 1 {
                        hex.push(b'0');
                    }
                    let mut out = Vec::new();
                    for par in hex.chunks(2) {
                        let s = std::str::from_utf8(par).unwrap_or("");
                        if let Ok(b) = u8::from_str_radix(s, 16) {
                            out.push(b);
                        }
                    }
                    Some(Token::Cadena(out))
                }
            }
            b'[' => {
                if self.profundidad >= MAX_PROFUNDIDAD_TOKEN {
                    // Cota de memoria (R150): ver diccionario.
                    self.truncado = true;
                    self.pos += 1;
                    return Some(Token::Numero(0.0));
                }
                self.pos += 1;
                self.profundidad += 1;
                let mut items = Vec::new();
                loop {
                    self.salta_espacios_y_comentarios();
                    if self.pos >= self.datos.len() {
                        break;
                    }
                    if self.datos[self.pos] == b']' {
                        self.pos += 1;
                        break;
                    }
                    match self.siguiente() {
                        // Cota de memoria (R150): se consume el
                        // resto del arreglo sin almacenarlo.
                        Some(t) => {
                            if items.len() < MAX_ITEMS_ARREGLO {
                                items.push(t)
                            } else {
                                self.truncado = true;
                            }
                        }
                        None => break,
                    }
                }
                self.profundidad -= 1;
                Some(Token::Array(items))
            }
            b'/' => {
                self.pos += 1;
                let inicio = self.pos;
                while self.pos < self.datos.len() {
                    let ch = self.datos[self.pos] as char;
                    if ch.is_whitespace()
                        || matches!(ch, '(' | ')' | '<' | '>' | '[' | ']' | '{' | '}' | '/' | '%')
                    {
                        break;
                    }
                    self.pos += 1;
                }
                let nombre = String::from_utf8_lossy(&self.datos[inicio..self.pos]).into_owned();
                // Nombres con escapes #XX
                let nombre = if nombre.contains('#') {
                    let mut decodificado = Vec::new();
                    let bs = nombre.as_bytes();
                    let mut i = 0;
                    while i < bs.len() {
                        if bs[i] == b'#' && i + 2 < bs.len() {
                            if let Ok(v) =
                                u8::from_str_radix(std::str::from_utf8(&bs[i + 1..i + 3]).unwrap_or(""), 16)
                            {
                                decodificado.push(v);
                                i += 3;
                                continue;
                            }
                        }
                        decodificado.push(bs[i]);
                        i += 1;
                    }
                    String::from_utf8_lossy(&decodificado).into_owned()
                } else {
                    nombre
                };
                Some(Token::Nombre(nombre))
            }
            // Delimitadores sueltos sin operador propio: se saltan.
            // Antes ')' y '{' caían en el brazo general, que no avanzaba
            // (el carácter es delimitador y el texto salía vacío): con
            // contenido cifrado o dañado el tokenizador giraba para
            // siempre en el mismo byte (v0.12, cuelgue Unicode).
            b']' | b'>' | b'}' | b')' | b'{' => {
                self.pos += 1;
                self.siguiente()
            }
            _ => {
                // Número o palabra
                let inicio = self.pos;
                while self.pos < self.datos.len() {
                    let ch = self.datos[self.pos] as char;
                    if ch.is_whitespace()
                        || matches!(ch, '(' | ')' | '<' | '>' | '[' | ']' | '{' | '}' | '/' | '%')
                    {
                        break;
                    }
                    self.pos += 1;
                }
                if inicio == self.pos {
                    // No se consumió nada (delimitador no contemplado
                    // arriba): avanzar un byte para garantizar progreso.
                    self.pos += 1;
                    return self.siguiente();
                }
                let texto = String::from_utf8_lossy(&self.datos[inicio..self.pos]).into_owned();
                if let Ok(n) = texto.parse::<f32>() {
                    Some(Token::Numero(n))
                } else if matches!(texto.as_str(), "." | "+." | "-.") {
                    // Punto suelto (v0.30): un número roto (p. ej. el
                    // tamaño ausente en "/F0 . Tf"). No es palabra ni
                    // operador: como operando vale 0.0 (el brazo Tf lo
                    // rechaza como tamaño y usa el de reserva; en
                    // coordenadas es degenerado pero seguro, nunca NaN).
                    // Sin esto el "." caía en la rama de operador
                    // desconocido, que vacía la pila y perdía el /F0.
                    Some(Token::Numero(0.0))
                } else {
                    Some(Token::Palabra(texto))
                }
            }
        }
    }

    /// Lee las entradas de un diccionario << ... >> (pos ya está tras
    /// el `<<` inicial). Cada entrada es /Clave valor; el valor es un
    /// único token (puede ser otro diccionario, un arreglo o una
    /// cadena). Los dicts de propiedades de BDC traen aquí el /MCID
    /// (v0.14). Con un tope de entradas por seguridad: un diccionario
    /// no puede tener más entradas que bytes, y un solo dict no debe
    /// acaparar el tokenizador.
    fn leer_diccionario(&mut self) -> Vec<(String, Token)> {
        let mut entradas: Vec<(String, Token)> = Vec::new();
        loop {
            self.salta_espacios_y_comentarios();
            if self.pos + 1 < self.datos.len()
                && self.datos[self.pos] == b'>'
                && self.datos[self.pos + 1] == b'>'
            {
                self.pos += 2;
                break;
            }
            if self.pos >= self.datos.len() || entradas.len() >= 10_000 {
                break;
            }
            // La clave debe ser un nombre (/Clave).
            if self.datos[self.pos] != b'/' {
                // Token inesperado dentro del diccionario (p. ej. el
                // resto de una referencia "12 0 R" cuyo primer número
                // se tomó como valor): consumir un token y seguir,
                // para no atascarse.
                let _ = self.siguiente();
                continue;
            }
            let clave = match self.siguiente() {
                Some(Token::Nombre(n)) => n,
                _ => continue,
            };
            // El valor es un único token. Si viene `>>` en vez de un
            // valor (diccionario mal formado), el diccionario termina
            // aquí: no consumir la siguiente clave como valor.
            self.salta_espacios_y_comentarios();
            if self.pos + 1 < self.datos.len()
                && self.datos[self.pos] == b'>'
                && self.datos[self.pos + 1] == b'>'
            {
                self.pos += 2;
                break;
            }
            match self.siguiente() {
                Some(v) => entradas.push((clave, v)),
                None => break,
            }
        }
        entradas
    }

    /// Lee una cadena literal (...) con escapes y anidamiento.
    fn leer_cadena_literal(&mut self) -> Vec<u8> {
        // pos está en '('
        self.pos += 1;
        let inicio_contenido = self.pos;
        let mut out = Vec::new();
        let mut nivel = 1;
        while self.pos < self.datos.len() && nivel > 0 {
            // Cota de memoria (R150): la cadena se sigue
            // consumiendo hasta su cierre, pero no se almacena
            // más allá del tope (la capacidad queda acotada).
            if out.len() > MAX_CADENA_TOKEN {
                out.truncate(MAX_CADENA_TOKEN);
                self.truncado = true;
            }
            let c = self.datos[self.pos];
            match c {
                b'(' => {
                    nivel += 1;
                    out.push(c);
                    self.pos += 1;
                }
                b')' => {
                    nivel -= 1;
                    if nivel > 0 {
                        out.push(c);
                    }
                    self.pos += 1;
                }
                b'\\' => {
                    self.pos += 1;
                    if self.pos >= self.datos.len() {
                        break;
                    }
                    let e = self.datos[self.pos];
                    match e {
                        b'n' => {
                            out.push(b'\n');
                            self.pos += 1;
                        }
                        b'r' => {
                            out.push(b'\r');
                            self.pos += 1;
                        }
                        b't' => {
                            out.push(b'\t');
                            self.pos += 1;
                        }
                        b'b' => {
                            out.push(0x08);
                            self.pos += 1;
                        }
                        b'f' => {
                            out.push(0x0C);
                            self.pos += 1;
                        }
                        b'(' | b')' | b'\\' => {
                            out.push(e);
                            self.pos += 1;
                        }
                        b'\n' => {
                            self.pos += 1;
                        } // continuación de línea
                        b'\r' => {
                            self.pos += 1;
                            if self.pos < self.datos.len() && self.datos[self.pos] == b'\n' {
                                self.pos += 1;
                            }
                        }
                        b'0'..=b'7' => {
                            let mut valor: u32 = 0;
                            let mut n = 0;
                            while n < 3
                                && self.pos < self.datos.len()
                                && (b'0'..=b'7').contains(&self.datos[self.pos])
                            {
                                valor = valor * 8 + (self.datos[self.pos] - b'0') as u32;
                                self.pos += 1;
                                n += 1;
                            }
                            out.push(valor as u8);
                        }
                        _ => {
                            out.push(e);
                            self.pos += 1;
                        }
                    }
                }
                _ => {
                    out.push(c);
                    self.pos += 1;
                }
            }
        }
        if nivel > 0 {
            // Cadena sin cerrar (v0.28): el archivo perdió el
            // paréntesis de cierre y la cadena se traga el resto del
            // stream, incluido su Tj. Se corta en el primer salto de
            // línea y se rebobina el tokenizador para que lo que sigue
            // se tokenice normal: si la línea termina en un operador
            // de texto (" Tj", " TJ", " '", ' "'), se rebobina hasta
            // él para que se ejecute y muestre la cadena; si no, se
            // rebobina tras la línea para que el ET siguiente (u otro
            // operador) la muestre. Los escapes se reprocesan sobre
            // la línea cortada (los ya procesados en `out` no casan
            // con las posiciones del original).
            let crudo = &self.datos[inicio_contenido..self.pos];
            let mut fin_linea = crudo.len();
            for (i, &c) in crudo.iter().enumerate() {
                if c == b'\n' || c == b'\r' {
                    fin_linea = i;
                    break;
                }
            }
            let mut linea = &crudo[..fin_linea];
            for sufijo in [b" Tj".as_slice(), b" TJ", b" '", b" \""] {
                if linea.len() >= sufijo.len()
                    && &linea[linea.len() - sufijo.len()..] == sufijo
                {
                    let op_len = sufijo.len() - 1; // sin el espacio
                    self.pos = inicio_contenido + (fin_linea - op_len);
                    linea = &linea[..linea.len() - sufijo.len()];
                    let mut r = procesar_escapes_cadena(linea);
                    if r.len() > MAX_CADENA_TOKEN {
                        r.truncate(MAX_CADENA_TOKEN);
                        self.truncado = true;
                    }
                    return r;
                }
            }
            self.pos = inicio_contenido + fin_linea;
            let mut r = procesar_escapes_cadena(linea);
            if r.len() > MAX_CADENA_TOKEN {
                r.truncate(MAX_CADENA_TOKEN);
                self.truncado = true;
            }
            return r;
        }
        out
    }
}

/// Procesa los escapes de una cadena literal cruda (v0.28): lo mismo
/// que el bucle de `leer_cadena_literal` para una línea ya cortada,
/// sin seguimiento de paréntesis (la cadena está rota y se corta en
/// el primer salto de línea).
pub(crate) fn procesar_escapes_cadena(crudo: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < crudo.len() {
        if crudo[i] == b'\\' && i + 1 < crudo.len() {
            let e = crudo[i + 1];
            match e {
                b'n' => {
                    out.push(b'\n');
                    i += 2;
                }
                b'r' => {
                    out.push(b'\r');
                    i += 2;
                }
                b't' => {
                    out.push(b'\t');
                    i += 2;
                }
                b'b' => {
                    out.push(0x08);
                    i += 2;
                }
                b'f' => {
                    out.push(0x0C);
                    i += 2;
                }
                b'(' | b')' | b'\\' => {
                    out.push(e);
                    i += 2;
                }
                b'\n' => {
                    i += 2;
                } // continuación de línea
                b'\r' => {
                    i += 2;
                    if i < crudo.len() && crudo[i] == b'\n' {
                        i += 1;
                    }
                }
                b'0'..=b'7' => {
                    let mut valor: u32 = 0;
                    let mut n = 0;
                    let mut j = i + 1;
                    while n < 3 && j < crudo.len() && (b'0'..=b'7').contains(&crudo[j]) {
                        valor = valor * 8 + (crudo[j] - b'0') as u32;
                        j += 1;
                        n += 1;
                    }
                    out.push(valor as u8);
                    i = j;
                }
                _ => {
                    out.push(e);
                    i += 2;
                }
            }
        } else {
            out.push(crudo[i]);
            i += 1;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Intérprete de texto
// ---------------------------------------------------------------------------

/// Matriz afín [a b c d e f]: x' = a*x + c*y + e ; y' = b*x + d*y + f
pub(crate) type Matriz = [f32; 6];

pub(crate) fn identidad() -> Matriz {
    [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]
}

/// Aplica "interior" y luego "exterior".
pub(crate) fn componer(exterior: Matriz, interior: Matriz) -> Matriz {
    let [a1, b1, c1, d1, e1, f1] = exterior;
    let [a2, b2, c2, d2, e2, f2] = interior;
    [
        a1 * a2 + c1 * b2,
        b1 * a2 + d1 * b2,
        a1 * c2 + c1 * d2,
        b1 * c2 + d1 * d2,
        a1 * e2 + c1 * f2 + e1,
        b1 * e2 + d1 * f2 + f1,
    ]
}

pub(crate) fn aplicar(m: Matriz, x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// Inversa de una matriz afín, o None si es singular (determinante
/// casi cero): el punto actual del trazado se guarda en coordenadas
/// de página y para aplanar una curva Bézier hay que volverlo a
/// espacio de usuario.
pub(crate) fn invertir(m: Matriz) -> Option<Matriz> {
    let [a, b, c, d, e, f] = m;
    let det = a * d - b * c;
    if det.abs() < 1e-9 {
        return None;
    }
    Some([
        d / det,
        -b / det,
        -c / det,
        a / det,
        (c * f - d * e) / det,
        (b * e - a * f) / det,
    ])
}

pub(crate) struct EstadoTexto {
    pub(crate) ctm: Matriz,
    pub(crate) pila_ctm: Vec<Matriz>,
    pub(crate) tm: Matriz,
    pub(crate) tlm: Matriz,
    pub(crate) fuente: Option<(String, f32)>,
    pub(crate) tc: f32,   // espaciado entre caracteres
    pub(crate) tw: f32,   // espaciado entre palabras
    pub(crate) th: f32,   // escala horizontal (%)
    pub(crate) tl: f32,   // interlineado
    pub(crate) en_texto: bool,
    /// Pila de bloques de contenido marcado (v0.87, R135): cada
    /// BDC/BMC apila Some(clase) si su etiqueta es /Artifact y None
    /// si es otro bloque; cada EMC desapila exactamente uno. La
    /// clase vigente es el Some más interior. Antes era un contador
    /// que cualquier EMC decrementaba: cerrar un /Span anidado en
    /// un artefacto filtraba el resto del artefacto al cuerpo, y
    /// Header/Footer se descartaban igual que la decoración.
    pub(crate) pila_artefacto: Vec<Option<ClaseArtefacto>>,
    pub(crate) tx: f32, // posición acumulada en el renglón actual (espacio de texto)
    /// Posición vertical acumulada (v0.17, WMode 1): en escritura
    /// vertical el texto avanza hacia abajo, no a la derecha; es el
    /// equivalente vertical de tx. Solo se usa con fuentes /WMode 1.
    pub(crate) ty: f32,
    /// Color de relleno (no trazado) vigente, RGB 0.0-1.0. Negro por defecto.
    pub(crate) color_texto: (f32, f32, f32),
    /// Color de trazado vigente (operadores RG/G/K), RGB 0.0-1.0.
    /// Es el color de las líneas dibujadas (subrayados, bordes).
    pub(crate) color_trazo: (f32, f32, f32),
    /// Ancho de línea vigente (operador w), en puntos. 1.0 por defecto.
    pub(crate) ancho_linea: f32,
    /// Patrón punteado vigente (operador d, v0.76 R78): (trazo,
    /// hueco) en puntos del primer par del array; None = sólido
    /// (array vacío). Sin esto todo trazo salía sólido.
    pub(crate) patron_punteado: Option<(f32, f32)>,
    /// Modo de renderizado de texto vigente (operador Tr): 0 = relleno,
    /// 1 = trazo, 2 = relleno + trazo, 3 = invisible. Los modos 1 y 2
    /// engrosan el glifo: es la negrita sintética que usan algunos
    /// productores (pintar el texto con trazo) cuando no incrustan la
    /// variante Bold de la fuente.
    pub(crate) modo_renderizado: u8,
    /// Elevación de texto vigente (operador Ts, v0.11): distancia en
    /// unidades de espacio de texto que sube (positivo) o baja
    /// (negativo) la línea base: superíndices y subíndices.
    pub(crate) elevacion: f32,
    /// Espacio de color vigente para sc/scn (v0.17, Paquete D): ya
    /// resuelto, con su función de tinte si es Separation/DeviceN.
    pub(crate) espacio_color: EspacioColorResuelto,
    /// Opacidad de relleno vigente (operador gs, ca; v0.17, Paquete D).
    /// 1.0 = opaco; 0.0 = invisible. El texto con ca=0 no llega al
    /// Word (se cuenta como invisible, igual que Tr 3).
    pub(crate) alfa_relleno: f32,
    /// Opacidad de trazo vigente (operador gs, CA; v0.17).
    pub(crate) alfa_trazo: f32,
    /// Pila de contenido marcado (v0.14): cada BDC/BMC apila el MCID
    /// de su bloque (None si no trae) y cada EMC lo desapila. El MCID
    /// vigente es la llave del fragmento en el árbol de estructura.
    pub(crate) pila_marcado: Vec<Option<u32>>,
}

impl EstadoTexto {
    pub(crate) fn nuevo() -> Self {
        EstadoTexto {
            ctm: identidad(),
            pila_ctm: Vec::new(),
            tm: identidad(),
            tlm: identidad(),
            fuente: None,
            tc: 0.0,
            tw: 0.0,
            th: 100.0,
            tl: 0.0,
            en_texto: false,
            pila_artefacto: Vec::new(),
            tx: 0.0,
            ty: 0.0,
            color_texto: (0.0, 0.0, 0.0),
            color_trazo: (0.0, 0.0, 0.0),
            ancho_linea: 1.0,
            patron_punteado: None,
            modo_renderizado: 0,
            elevacion: 0.0,
            espacio_color: EspacioColorResuelto::Rgb,
            alfa_relleno: 1.0,
            alfa_trazo: 1.0,
            pila_marcado: Vec::new(),
        }
    }
}

#[cfg(test)]
mod pruebas_mapeo_fuentes {
    use super::{familia_de_basefont, gemela_metrica, glifo_simbolo, nombre_glifo_a_char};
    use super::{fuente_por_defecto, InfoFuente};

    #[test]
    fn r20_bbding_sin_tounicode_da_checkmark_no_comilla() {
        // (v0.61, R20) La fuente bbding del OmniDocBench trae
        // ToUnicode vacío y sin Differences: el código 34 caía a
        // CP1252 (`"`). Por la tabla publicada de bbding, 33 es
        // \Checkmark y 34 es \CheckmarkBold.
        assert_eq!(glifo_simbolo("bbding", 33), Some('✓'));
        assert_eq!(glifo_simbolo("bbding", 34), Some('✔'));
        assert_eq!(glifo_simbolo("bbding", 35), None);
        // El prefijo de subconjunto no impide el reconocimiento.
        assert_eq!(glifo_simbolo("QSUGRR+bbding", 34), Some('✔'));
        // Una fuente de texto normal no se toca.
        assert_eq!(glifo_simbolo("NimbusRomNo9L-Regu", 34), None);
        // Nombres de glifo en Differences.
        assert_eq!(nombre_glifo_a_char("checkmark"), Some('✓'));
        assert_eq!(nombre_glifo_a_char("checkmarkbold"), Some('✔'));
        // Y el camino completo: decodificar con familia bbding.
        let mut info: InfoFuente = fuente_por_defecto().clone();
        info.familia_original = "bbding".to_string();
        assert_eq!(info.decodificar(34).as_deref(), Some("✔"));
        assert_eq!(info.decodificar(33).as_deref(), Some("✓"));
    }

    #[test]
    fn inventario_cosmos_a_fuentes_de_word() {
        // Inventario del Cosmos v0.41: lo que declaraba el .docx.
        assert_eq!(gemela_metrica("AGaramond"), "Garamond");
        assert_eq!(gemela_metrica("Frutiger"), "Calibri");
        assert_eq!(gemela_metrica("Frutiger Light"), "Calibri Light");
        assert_eq!(gemela_metrica("HelveticaNeue"), "Arial");
        assert_eq!(gemela_metrica("|______GillSans"), "Calibri");
        assert_eq!(gemela_metrica("Courier"), "Courier New");
        // Ya la trae Word: no se toca.
        assert_eq!(gemela_metrica("Calibri"), "Calibri");
    }

    #[test]
    fn basefont_completo_con_subconjunto_y_estilo() {
        assert_eq!(familia_de_basefont("EINONG+AGaramond-Regular"), "Garamond");
        assert_eq!(familia_de_basefont("EINONE+Frutiger-Light"), "Calibri Light");
        assert_eq!(familia_de_basefont("EHPIOJ+Frutiger-Bold"), "Calibri");
        assert_eq!(familia_de_basefont("EHPFFA+HelveticaNeue-Bold"), "Arial");
        assert_eq!(familia_de_basefont("EIOALA+|______GillSans"), "Calibri");
        assert_eq!(familia_de_basefont("EIACAL+Courier"), "Courier New");
    }

    #[test]
    fn fuentes_del_padron_pasan_tal_cual() {
        // Padrón STUNAM (v0.45, WB): el PDF trae Calibri y Consolas
        // incrustadas (BCDEEE+Calibri, BCDFEE+Consolas). Ninguna está
        // en la tabla de gemelas: se escriben tal cual, sin mapeo ni
        // cadena de respaldo. Que el informe diga «Fuente principal:
        // Consolas» no es un error de mapeo: los nombres y los
        // expedientes van en Consolas en el propio PDF y suman más
        // caracteres que los números en Calibri.
        assert_eq!(gemela_metrica("Consolas"), "Consolas");
        assert_eq!(gemela_metrica("Calibri"), "Calibri");
        assert_eq!(familia_de_basefont("BCDEEE+Calibri"), "Calibri");
        assert_eq!(familia_de_basefont("BCDFEE+Consolas"), "Consolas");
        assert_eq!(familia_de_basefont("BCDGEE+Calibri-Bold"), "Calibri");
    }

    #[test]
    fn simbolos_y_desconocidos_no_se_tocan() {
        // Mapearlas rompería los glifos.
        assert_eq!(gemela_metrica("Symbol"), "Symbol");
        assert_eq!(gemela_metrica("ZapfDingbats"), "ZapfDingbats");
        assert_eq!(gemela_metrica("Wingdings"), "Wingdings");
        // Sin clasificación clara no se adivina nada.
        assert_eq!(gemela_metrica("OpticalBeta"), "OpticalBeta");
        assert_eq!(gemela_metrica("Montserrat"), "Montserrat");
    }

    #[test]
    fn peso_light_solo_cuando_el_destino_lo_tiene() {
        // Calibri Light existe en Word; Garamond Light, no.
        assert_eq!(gemela_metrica("Frutiger Light"), "Calibri Light");
        assert_eq!(gemela_metrica("AGaramond Light"), "Garamond");
        // Medium equivale al regular: se descarta.
        assert_eq!(gemela_metrica("Frutiger Medium"), "Calibri");
    }

    #[test]
    fn clones_urw_y_linux_a_su_fuente_de_office() {
        assert_eq!(gemela_metrica("Helvetica"), "Arial");
        assert_eq!(gemela_metrica("Times"), "Times New Roman");
        assert_eq!(gemela_metrica("Nimbus Sans"), "Arial");
        assert_eq!(gemela_metrica("Nimbus Roman"), "Times New Roman");
        assert_eq!(gemela_metrica("Nimbus Mono PS"), "Courier New");
        assert_eq!(gemela_metrica("NimbusRomNo9L"), "Times New Roman");
        assert_eq!(gemela_metrica("NimbusSanL"), "Arial");
        assert_eq!(gemela_metrica("NimbusMonL"), "Courier New");
        assert_eq!(gemela_metrica("P052"), "Palatino Linotype");
        assert_eq!(gemela_metrica("C059"), "Century Schoolbook");
        assert_eq!(gemela_metrica("URW Bookman"), "Bookman Old Style");
        assert_eq!(gemela_metrica("URW Gothic"), "Century Gothic");
        assert_eq!(gemela_metrica("DejaVu Sans"), "Arial");
        assert_eq!(gemela_metrica("DejaVu Serif"), "Times New Roman");
        assert_eq!(gemela_metrica("DejaVu Sans Mono"), "Courier New");
        // Lo que ya estaba: gemelas de LibreOffice y PostScript.
        assert_eq!(gemela_metrica("Arimo"), "Arial");
        assert_eq!(gemela_metrica("Carlito"), "Calibri");
        assert_eq!(gemela_metrica("TimesNewRomanPSMT"), "Times New Roman");
    }
}
