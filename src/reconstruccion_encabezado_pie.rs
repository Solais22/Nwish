//! Detección de encabezado/pie repetidos (v0.56, P0 de la
//! verificación de la comparación de motores).
//!
//! Regla general para cualquier PDF: una línea de texto es
//! encabezado o pie repetido si aparece en la mayoría de las páginas
//! (al menos 2 y al menos el 50%) en la misma zona — encabezado:
//! y < 60 pt desde arriba; pie: y > alto − 55 pt desde abajo — con
//! la misma plantilla (mismo texto salvo el número de página, que
//! se deja como hueco), la misma alineación y la posición vertical
//! dentro de ±6 pt de la mediana. El número se convierte en campo
//! PAGE (y el total en NUMPAGES) y el bloque se escribe una sola
//! vez en la parte header/footer del Word, en vez de repetirse como
//! párrafos anclados en cada página: corregir el nombre en el pie
//! corrige todos (la edición de Apryse).
//!
//! No se detecta: un bloque que cambia de texto de página en
//! página (salvo el número), un bloque en una sola página, una
//! línea que es solo el número (eso ya lo trata `pie_numero`), ni
//! la marca de producción (fecha + hora + página), que ya se
//! descarta en la reconstrucción. Un hueco de número solo se
//! convierte en campo si sus valores son plausibles como número de
//! página (distintos, no decrecientes, +1 por página en la mayoría
//! de los pasos) o como total (iguales en todas las páginas); si
//! no, el número queda como texto literal y la línea se detecta
//! como repetida literal (o no se detecta, si los valores difieren).

use crate::documento_logico::{ParteRepetida, SegmentoRepetido};
use crate::lineas::{Corrida, VertAlign};
use crate::pdf_entrada::{ClaseArtefacto, Fragmento, PaginaExtraida};
use crate::reconstruccion_figuras::es_marca_produccion;
use std::collections::HashMap;

/// Ancho de la zona de encabezado, en puntos desde arriba (igual
/// que el folio: `es_folio_pagina`). En páginas más altas que
/// carta/A4 la zona escala con el alto (ver `limite_encabezado`).
pub(crate) const ZONA_ENCABEZADO_PT: f32 = 60.0;
/// Ancho de la zona de pie, en puntos desde abajo (igual que el pie
/// del cuerpo: alto − 55). En páginas altas escala igual que la de
/// encabezado (ver `limite_pie`).
pub(crate) const ZONA_PIE_PT: f32 = 55.0;
/// Alto a partir del cual la zona escala: por encima de carta
/// (792 pt) y A4 (842 pt) — legal, tabloide — el margen superior
/// crece con el formato y un fijo de 60 pt deja el encabezado
/// corrido en el cuerpo, repetido en cada página.
const ALTO_PAGINA_GRANDE_PT: f32 = 850.0;
/// Tolerancia de posición vertical de una línea repetida, en puntos.
const TOLERANCIA_Y_PT: f32 = 6.0;
/// Umbral de mayoría: la plantilla debe aparecer en al menos el
/// 50% de las páginas (y en al menos 2).
const UMBRAL_MAYORIA: f32 = 0.5;
/// Máximo de líneas repetidas por zona que se llevan al header/footer.
const MAX_LINEAS_ZONA: usize = 3;
/// La alineación mayoritaria de una plantilla debe cubrir al menos
/// el 70% de sus apariciones (igual que la regla de paridad de
/// `pie_numero_par`).
const UMBRAL_ALINEACION: f32 = 0.7;
/// Un hueco PAGE es válido si en al menos el 80% de los pasos entre
/// páginas consecutivas el valor crece lo mismo que la página.
const UMBRAL_PASO_PAGINA: f32 = 0.8;

/// Zona de una línea repetida: encabezado (arriba) o pie (abajo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Zona {
    Encabezado,
    Pie,
}

/// Tipo de hueco de número en una plantilla: número de página
/// (campo PAGE) o total de páginas (campo NUMPAGES).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TipoHueco {
    Pagina,
    Total,
}

/// Un hueco de número dentro del texto unido de una línea: rango de
/// bytes y tipo. Los huecos inválidos (ver `validar_hueco`) se dejan
/// como texto literal.
#[derive(Debug, Clone)]
struct Hueco {
    inicio: usize,
    fin: usize,
    tipo: TipoHueco,
    /// ¿El hueco sigue siendo campo tras la validación? Falso =
    /// queda como texto literal.
    valido: bool,
}

/// Una línea de texto agrupada por línea base, con el índice
/// original de cada fragmento en la página (para marcar los
/// repetidos en el bucle de página).
struct LineaIdx {
    fragmentos: Vec<(usize, Fragmento)>,
    x: f32,
    y: f32,
    tamano: f32,
}

/// Agrupa los fragmentos de una página en líneas por línea base
/// (±2,5 pt, el mismo umbral que `agrupar_lineas`), sin descartar
/// la zona de pie: `agrupar_lineas` la descarta (y > alto − 55) y
/// aquí es justo la zona que se busca. La entrada lleva el índice
/// original de cada fragmento en la página (para marcar los
/// repetidos); la salida lo conserva.
fn agrupar_lineas_idx(fragmentos: &[(usize, Fragmento)]) -> Vec<LineaIdx> {
    let mut orden: Vec<&(usize, Fragmento)> = fragmentos.iter().collect();
    orden.sort_by(|a, b| {
        a.1.y.partial_cmp(&b.1.y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1.x.partial_cmp(&b.1.x).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut lineas: Vec<LineaIdx> = Vec::new();
    for (i, f) in orden {
        if let Some(ultima) = lineas.last_mut() {
            if (f.y - ultima.y).abs() <= 2.5 {
                ultima.fragmentos.push((*i, (*f).clone()));
                ultima.tamano = ultima.tamano.max(f.tamano);
                continue;
            }
        }
        lineas.push(LineaIdx {
            fragmentos: vec![(*i, (*f).clone())],
            x: f.x,
            y: f.y,
            tamano: f.tamano,
        });
    }
    for l in &mut lineas {
        l.fragmentos
            .sort_by(|a, b| a.1.x.partial_cmp(&b.1.x).unwrap_or(std::cmp::Ordering::Equal));
        l.x = l.fragmentos.first().map(|(_, f)| f.x).unwrap_or(0.0);
    }
    lineas
}

/// Une los fragmentos de una línea en un texto con un espacio
/// entre fragmentos separados (hueco > 2 pt), devolviendo el texto
/// y los tramos (inicio, fin, índice en la lista) para mapear cada
/// hueco de número a su fragmento de origen.
fn unir_linea(fragmentos: &[&Fragmento]) -> (String, Vec<(usize, usize, usize)>) {
    let mut texto = String::new();
    let mut tramos = Vec::new();
    for (k, f) in fragmentos.iter().enumerate() {
        if k > 0 {
            let prev = fragmentos[k - 1];
            if f.x - (prev.x + prev.ancho) > 2.0 && !texto.ends_with(char::is_whitespace) {
                texto.push(' ');
            }
        }
        let inicio = texto.len();
        texto.push_str(&f.texto);
        tramos.push((inicio, texto.len(), k));
    }
    (texto, tramos)
}

/// Divide un texto en palabras con sus rangos de bytes.
fn tokens(texto: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    let mut inicio: Option<usize> = None;
    for (i, c) in texto.char_indices() {
        if c.is_whitespace() {
            if let Some(s) = inicio.take() {
                out.push((s, i, &texto[s..i]));
            }
        } else if inicio.is_none() {
            inicio = Some(i);
        }
    }
    if let Some(s) = inicio.take() {
        out.push((s, texto.len(), &texto[s..]));
    }
    out
}

/// Dígitos de un token, ignorando puntuación en los bordes
/// ("6.", "(6)", "6,"). None si el token no es un número.
fn numero_token(t: &str) -> Option<&str> {
    let t = t.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) {
        Some(t)
    } else {
        None
    }
}

/// ¿El token es una palabra de número de página ("Página",
/// "Pagina", "Page", sin importar la capitalización)?
fn es_palabra_pagina(t: &str) -> bool {
    let t = t.trim_matches(|c: char| !c.is_alphanumeric());
    let min = t.to_lowercase();
    min == "página" || min == "pagina" || min == "page"
}

/// ¿El token es "de"/"of" (para "Página N de M")?
fn es_de(t: &str) -> bool {
    let min = t.to_lowercase();
    min == "de" || min == "of"
}

/// Busca los huecos de número de página en el texto unido de una
/// línea: "Página N", "Página N de M", "N de M", "N / M", "N/M",
/// un número al final (folio a la derecha) o al principio (folio
/// a la izquierda). Los rangos son de bytes en `texto`.
fn buscar_huecos(texto: &str) -> Vec<Hueco> {
    let toks = tokens(texto);
    let mut huecos: Vec<Hueco> = Vec::new();
    let mut consumido: Vec<bool> = vec![false; toks.len()];
    let mut k = 0;
    while k < toks.len() {
        if consumido[k] {
            k += 1;
            continue;
        }
        let (_, _, t) = toks[k];
        // "N/M" en un solo token.
        if let Some(barra) = t.find('/') {
            let (izq, der) = (&t[..barra], &t[barra + 1..]);
            if let (Some(_), Some(_)) = (numero_token(izq), numero_token(der)) {
                let (s, e, _) = toks[k];
                let barra_abs = s + barra;
                huecos.push(Hueco { inicio: s, fin: barra_abs, tipo: TipoHueco::Pagina, valido: true });
                huecos.push(Hueco { inicio: barra_abs + 1, fin: e, tipo: TipoHueco::Total, valido: true });
                consumido[k] = true;
                k += 1;
                continue;
            }
        }
        // "Página N [de M]".
        if es_palabra_pagina(t) {
            if let Some((_, _, sig)) = toks.get(k + 1) {
                if let Some(num) = numero_token(sig) {
                    let (s, _, _) = toks[k + 1];
                    let off = s + sig.find(num).unwrap_or(0);
                    huecos.push(Hueco { inicio: off, fin: off + num.len(), tipo: TipoHueco::Pagina, valido: true });
                    consumido[k] = true;
                    consumido[k + 1] = true;
                    if let (Some((_, _, de)), Some((_, _, tot))) = (toks.get(k + 2), toks.get(k + 3)) {
                        if es_de(de) {
                            if let Some(num2) = numero_token(tot) {
                                let (s2, _, _) = toks[k + 3];
                                let off2 = s2 + tot.find(num2).unwrap_or(0);
                                huecos.push(Hueco { inicio: off2, fin: off2 + num2.len(), tipo: TipoHueco::Total, valido: true });
                                consumido[k + 2] = true;
                                consumido[k + 3] = true;
                            }
                        }
                    }
                    k += 1;
                    continue;
                }
            }
        }
        // "N de M" / "N / M" sin la palabra Página.
        if numero_token(t).is_some() {
            if let (Some((_, _, sig)), Some((_, _, tot))) = (toks.get(k + 1), toks.get(k + 2)) {
                if (es_de(sig) || *sig == "/") && numero_token(tot).is_some() {
                    let (s, _, _) = toks[k];
                    let num = numero_token(t).unwrap();
                    let off = s + t.find(num).unwrap_or(0);
                    huecos.push(Hueco { inicio: off, fin: off + num.len(), tipo: TipoHueco::Pagina, valido: true });
                    let (s2, _, _) = toks[k + 2];
                    let num2 = numero_token(tot).unwrap();
                    let off2 = s2 + tot.find(num2).unwrap_or(0);
                    huecos.push(Hueco { inicio: off2, fin: off2 + num2.len(), tipo: TipoHueco::Total, valido: true });
                    consumido[k] = true;
                    consumido[k + 1] = true;
                    consumido[k + 2] = true;
                    k += 1;
                    continue;
                }
            }
            // Número al final (folio a la derecha) o al principio
            // (folio a la izquierda), con otro texto en la línea.
            if toks.len() > 1 && (k == toks.len() - 1 || k == 0) {
                let (s, _, _) = toks[k];
                let num = numero_token(t).unwrap();
                let off = s + t.find(num).unwrap_or(0);
                huecos.push(Hueco { inicio: off, fin: off + num.len(), tipo: TipoHueco::Pagina, valido: true });
                consumido[k] = true;
                k += 1;
                continue;
            }
        }
        k += 1;
    }
    huecos.sort_by_key(|h| h.inicio);
    huecos
}

/// Plantilla de una línea: su texto con cada hueco válido
/// reemplazado por su marcador ("{PAGINA}" / "{TOTAL}"), espacios
/// colapsados. Dos líneas con la misma plantilla son el mismo
/// bloque repetido con distinto número de página.
fn plantilla_de(texto: &str, huecos: &[Hueco]) -> String {
    let mut s = String::new();
    let mut pos = 0;
    for h in huecos {
        if !h.valido {
            continue;
        }
        s.push_str(&texto[pos..h.inicio]);
        s.push_str(match h.tipo {
            TipoHueco::Pagina => "{PAGINA}",
            TipoHueco::Total => "{TOTAL}",
        });
        pos = h.fin;
    }
    s.push_str(&texto[pos..]);
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Cubo de alineación de una línea por su centro horizontal:
/// izquierda (< 40% del ancho), derecha (> 60%) o centro.
fn cubo_alineacion(x0: f32, x1: f32, ancho_pagina: f32) -> &'static str {
    let centro = (x0 + x1) / 2.0;
    if centro < 0.4 * ancho_pagina {
        "left"
    } else if centro > 0.6 * ancho_pagina {
        "right"
    } else {
        "center"
    }
}

/// Límite de la zona de encabezado según el alto de página
/// (v0.63, R33): 60 pt en carta/A4; en páginas más altas escala
/// al 16% del alto (tope 200 pt), porque el margen superior de
/// los formatos grandes (legal, tabloide) es proporcionalmente
/// más profundo y el encabezado corrido caía fuera de la zona
/// fija, repetido como párrafos del cuerpo en cada página. El
/// tope deja fuera la fila de encabezado de una tabla que abre
/// la página (en el caso medido, tabloide 1224 pt: encabezado a
/// y≈176, fila de tabla a y≈227, límite 196).
fn limite_encabezado(alto: f32) -> f32 {
    if alto > ALTO_PAGINA_GRANDE_PT {
        (alto * 0.16).clamp(ZONA_ENCABEZADO_PT, 200.0)
    } else {
        ZONA_ENCABEZADO_PT
    }
}

/// Límite de la zona de pie según el alto de página (v0.63, R33):
/// 55 pt en carta/A4; en páginas altas, el 7% del alto (la misma
/// proporción que 55 pt en carta), con tope de 110 pt.
fn limite_pie(alto: f32) -> f32 {
    if alto > ALTO_PAGINA_GRANDE_PT {
        (alto * 0.07).clamp(ZONA_PIE_PT, 110.0)
    } else {
        ZONA_PIE_PT
    }
}

/// Zona de una línea por su y (desde arriba): encabezado si está
/// en la zona superior, pie si está en la zona inferior (ambas
/// escalan en páginas grandes, R33).
fn zona_de(y: f32, alto: f32) -> Option<Zona> {
    if y < limite_encabezado(alto) {
        Some(Zona::Encabezado)
    } else if y > alto - limite_pie(alto) {
        Some(Zona::Pie)
    } else {
        None
    }
}

/// Zona de una línea (v0.87, R135): si el productor la declaró
/// encabezado o pie con `/Artifact << /Subtype /Header|/Footer >>`,
/// esa declaración manda sobre la posición — un encabezado
/// profundo (bajo la zona de 60 pt) o un pie alto ya no quedan
/// fuera del detector por geometría. Sin marca, la zona es la de
/// siempre por y.
fn zona_linea(frags: &[&Fragmento], y: f32, alto: f32) -> Option<Zona> {
    for f in frags {
        match f.artefacto {
            Some(ClaseArtefacto::Encabezado) => return Some(Zona::Encabezado),
            Some(ClaseArtefacto::Pie) => return Some(Zona::Pie),
            _ => {}
        }
    }
    zona_de(y, alto)
}

/// Una aparición de una línea de zona en una página.
struct Ocurrencia {
    zona: Zona,
    /// Texto unido de la línea (para reconstruir la plantilla
    /// corregida).
    texto: String,
    /// Huecos de número de la línea (con su validez tras validar).
    huecos: Vec<Hueco>,
    /// Plantilla actual (con los huecos válidos como marcadores).
    plantilla: String,
    cubo: &'static str,
    y: f32,
    pagina: usize,
    /// La línea, para construir las corridas del representante.
    linea: Vec<Fragmento>,
}

/// Resultado del pre-pase: los bloques repetidos por zona.
#[derive(Debug, Default)]
pub(crate) struct RepetidosDetectados {
    pub encabezado: Vec<SegmentoRepetido>,
    pub pie: Vec<SegmentoRepetido>,
}

/// ¿El hueco j de un grupo es válido como campo? PAGE: los valores
/// son distintos, no decrecen con la página y crecen +1 por página
/// en la mayoría de los pasos. TOTAL: iguales en todas las páginas.
fn hueco_valido(grupo: &[usize], ocurrencias: &[Ocurrencia], j: usize) -> bool {
    let mut valores: Vec<(usize, u32)> = Vec::new();
    for &idx in grupo {
        let o = &ocurrencias[idx];
        // El j-ésimo hueco válido de cada ocurrencia es el mismo
        // marcador de la plantilla (misma plantilla, mismo orden).
        let validos: Vec<&Hueco> = o.huecos.iter().filter(|h| h.valido).collect();
        if j >= validos.len() {
            return false;
        }
        let h = validos[j];
        let valor = &o.texto[h.inicio..h.fin];
        let Ok(n) = valor.parse::<u32>() else {
            return false;
        };
        valores.push((o.pagina, n));
    }
    if valores.is_empty() {
        return false;
    }
    let tipo = ocurrencias[grupo[0]]
        .huecos
        .iter()
        .filter(|h| h.valido)
        .nth(j)
        .map(|h| h.tipo)
        .unwrap_or(TipoHueco::Pagina);
    match tipo {
        TipoHueco::Total => valores.iter().all(|(_, n)| *n == valores[0].1),
        TipoHueco::Pagina => {
            let distintos: std::collections::HashSet<u32> =
                valores.iter().map(|(_, n)| *n).collect();
            if distintos.len() < 2 {
                return false;
            }
            let mut ordenados = valores.clone();
            ordenados.sort_by_key(|(p, _)| *p);
            let mut pasos = 0;
            let mut buenos = 0;
            for w in ordenados.windows(2) {
                let (p1, n1) = w[0];
                let (p2, n2) = w[1];
                if p2 <= p1 {
                    continue;
                }
                pasos += 1;
                if n2 as i64 - n1 as i64 == p2 as i64 - p1 as i64 {
                    buenos += 1;
                }
            }
            if pasos == 0 {
                return false;
            }
            buenos as f32 / pasos as f32 >= UMBRAL_PASO_PAGINA
        }
    }
}

/// Mediana de una lista de valores (copia ordenada).
fn mediana(mut xs: Vec<f32>) -> f32 {
    if xs.is_empty() {
        return 0.0;
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = xs.len();
    if n % 2 == 1 {
        xs[n / 2]
    } else {
        (xs[n / 2 - 1] + xs[n / 2]) / 2.0
    }
}

/// Construye las partes (texto literal + campos) del representante
/// de un segmento a partir de su línea y sus huecos válidos. Los
/// huecos que cruzan dos fragmentos (un número partido en dos Tj)
/// se emiten una sola vez, en el fragmento donde terminan; el
/// espacio entre fragmentos (que `unir_linea` pone y ningún tramo
/// cubre) sale como literal con el formato del fragmento anterior.
fn partes_de(linea: &[Fragmento], texto: &str, huecos: &[Hueco]) -> Vec<ParteRepetida> {
    let (_, tramos) = unir_linea(&linea.iter().collect::<Vec<_>>());
    let mut partes: Vec<ParteRepetida> = Vec::new();
    let mut emitidos: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for (k, f) in linea.iter().enumerate() {
        let (inicio, fin, _) = tramos[k];
        let mut pos = inicio;
        for (hi, h) in huecos.iter().filter(|h| h.valido).enumerate() {
            if emitidos.contains(&hi) {
                continue;
            }
            if h.inicio >= fin || h.fin <= inicio {
                continue;
            }
            let corte_ini = h.inicio.max(inicio);
            let corte_fin = h.fin.min(fin);
            if corte_ini > pos {
                push_texto(&mut partes, f, &texto[pos..corte_ini]);
            }
            if h.fin <= fin {
                match h.tipo {
                    TipoHueco::Pagina => partes.push(ParteRepetida::Pagina),
                    TipoHueco::Total => partes.push(ParteRepetida::TotalPaginas),
                }
                emitidos.insert(hi);
            }
            pos = corte_fin;
        }
        if fin > pos {
            push_texto(&mut partes, f, &texto[pos..fin]);
        }
        // El espacio entre este fragmento y el siguiente.
        if let Some((sig_inicio, _, _)) = tramos.get(k + 1) {
            if *sig_inicio > fin {
                push_texto(&mut partes, f, &texto[fin..*sig_inicio]);
            }
        }
    }
    // Sin partes (línea vacía tras los huecos): una corrida vacía no
    // vale; el segmento se descarta en quien llama.
    partes
}

/// Añade texto literal como corrida con el formato del fragmento,
/// fusionándolo con la corrida anterior si tiene el mismo formato.
fn push_texto(partes: &mut Vec<ParteRepetida>, f: &Fragmento, texto: &str) {
    if texto.is_empty() {
        return;
    }
    let corrida = |f: &Fragmento, texto: &str| Corrida {
        texto: texto.to_string(),
        negrita: f.negrita,
        cursiva: f.cursiva,
        subrayado: f.subrayado,
        tachado: f.tachado,
        vert_align: VertAlign::Ninguno,
        resaltado: f.resaltado.clone(),
        tamano: f.tamano,
        fuente: f.fuente.clone(),
        color: f.color,
        enlace: None,
        enlace_interno: None,
        nota_pie: None,
        campo_formulario: None,
        lang: f.lang.clone(),
    
        espaciado_letra_pt: 0.0,
    };
    if let Some(ParteRepetida::Texto(ultima)) = partes.last_mut() {
        if ultima.negrita == f.negrita
            && ultima.cursiva == f.cursiva
            && ultima.subrayado == f.subrayado
            && ultima.tachado == f.tachado
            && (ultima.tamano - f.tamano).abs() < 0.01
            && ultima.fuente == f.fuente
            && ultima.color == f.color
            && ultima.resaltado == f.resaltado
            && ultima.lang == f.lang
        {
            ultima.texto.push_str(texto);
            return;
        }
    }
    partes.push(ParteRepetida::Texto(corrida(f, texto)));
}

/// Detecta los bloques repetidos de todas las páginas del PDF.
/// Pre-pase de la reconstrucción: se llama una vez, antes del
/// bucle de página, sobre las páginas ya expandidas y recortadas.
pub(crate) fn detectar_repetidos(paginas: &[PaginaExtraida]) -> RepetidosDetectados {
    let mut resultado = RepetidosDetectados::default();
    let n = paginas.len();
    if n < 2 {
        return resultado;
    }
    // 1. Ocurrencias: líneas de zona de cada página (sin la marca
    // de producción, que ya se descarta en la reconstrucción).
    let mut ocurrencias: Vec<Ocurrencia> = Vec::new();
    for (idx_pagina, pagina) in paginas.iter().enumerate() {
        let es_slug: Vec<bool> = (0..pagina.fragmentos.len())
            .map(|i| es_marca_produccion(&pagina.fragmentos, i))
            .collect();
        let limpios: Vec<(usize, Fragmento)> = pagina
            .fragmentos
            .iter()
            .enumerate()
            // (v0.87, R135) Lo declarado encabezado/pie no es marca
            // de producción aunque traiga fecha, hora y página.
            .filter(|(i, f)| !es_slug[*i] || f.artefacto.is_some())
            .map(|(i, f)| (i, f.clone()))
            .collect();
        for linea in agrupar_lineas_idx(&limpios) {
            let frags: Vec<&Fragmento> =
                linea.fragmentos.iter().map(|(_, f)| f).collect();
            let (texto, _) = unir_linea(&frags);
            let huecos = buscar_huecos(&texto);
            let plantilla = plantilla_de(&texto, &huecos);
            // Sin texto literal (solo el número, o solo símbolos):
            // no es un bloque repetido (el folio solo ya lo trata
            // `pie_numero`).
            let literal: String = plantilla
                .replace("{PAGINA}", "")
                .replace("{TOTAL}", "");
            if !literal.chars().any(|c| c.is_alphanumeric()) {
                continue;
            }
            if plantilla.chars().count() > 300 {
                continue;
            }
            let Some(zona) = zona_linea(&frags, linea.y, pagina.alto_pt) else {
                continue;
            };
            let x0 = frags.first().map(|f| f.x).unwrap_or(0.0);
            let x1 = frags.last().map(|f| f.x + f.ancho).unwrap_or(0.0);
            ocurrencias.push(Ocurrencia {
                zona,
                texto,
                huecos,
                plantilla,
                cubo: cubo_alineacion(x0, x1, pagina.ancho_pt),
                y: linea.y,
                pagina: idx_pagina,
                linea: frags.iter().map(|f| (*f).clone()).collect(),
            });
        }
    }
    if ocurrencias.is_empty() {
        return resultado;
    }
    // 2. Agrupar por (zona, plantilla); validar los huecos de cada
    // grupo y corregir los inválidos a texto literal.
    let mut grupos = agrupar_por_plantilla(&ocurrencias);
    let mut hay_correccion = false;
    for indices in grupos.values() {
        let n_huecos = ocurrencias[indices[0]]
            .huecos
            .iter()
            .filter(|h| h.valido)
            .count();
        // Primero se decide qué huecos son inválidos (con los
        // índices todavía intactos) y después se aplican las
        // correcciones: invalidar un hueco desplaza los índices de
        // los siguientes.
        let mut invalidos: Vec<usize> = Vec::new();
        for j in 0..n_huecos {
            if !hueco_valido(indices, &ocurrencias, j) {
                invalidos.push(j);
            }
        }
        if !invalidos.is_empty() {
            hay_correccion = true;
            for &idx in indices {
                let validos: Vec<usize> = ocurrencias[idx]
                    .huecos
                    .iter()
                    .enumerate()
                    .filter(|(_, h)| h.valido)
                    .map(|(k, _)| k)
                    .collect();
                for &j in &invalidos {
                    if let Some(&pos) = validos.get(j) {
                        ocurrencias[idx].huecos[pos].valido = false;
                    }
                }
            }
        }
    }
    if hay_correccion {
        for o in ocurrencias.iter_mut() {
            o.plantilla = plantilla_de(&o.texto, &o.huecos);
        }
        grupos = agrupar_por_plantilla(&ocurrencias);
    }
    // 3. De cada grupo, un segmento si llega a la mayoría, con la
    // posición vertical dentro de ±6 pt de la mediana y una
    // alineación mayoritaria clara (≥70%).
    for ((zona, _), indices) in grupos.iter() {
        // Una aparición por página (la primera): una plantilla dos
        // veces en la misma página no cuenta doble.
        let mut por_pagina: HashMap<usize, usize> = HashMap::new();
        for &idx in indices {
            por_pagina
                .entry(ocurrencias[idx].pagina)
                .or_insert(idx);
        }
        let mut idxs: Vec<usize> = por_pagina.values().copied().collect();
        idxs.sort_by_key(|&i| ocurrencias[i].pagina);
        if idxs.len() < 2 || (idxs.len() as f32) < n as f32 * UMBRAL_MAYORIA {
            continue;
        }
        let y_med = mediana(idxs.iter().map(|&i| ocurrencias[i].y).collect());
        idxs.retain(|&i| (ocurrencias[i].y - y_med).abs() <= TOLERANCIA_Y_PT);
        if idxs.len() < 2 || (idxs.len() as f32) < n as f32 * UMBRAL_MAYORIA {
            continue;
        }
        // Alineación: primero la paridad (si el bloque alterna de
        // lado, la mayoría global es 50/50 y no hay mayoría clara:
        // comprobar la paridad ANTES que la mayoría global, o un
        // bloque que alterna se descartaría). Si no alterna, la
        // alineación mayoritaria debe cubrir al menos el 70%.
        let alineacion: String;
        let mut alineacion_par: Option<String> = None;
        let impares: Vec<usize> = idxs
            .iter()
            .copied()
            .filter(|&i| ocurrencias[i].pagina % 2 == 0)
            .collect();
        let pares: Vec<usize> = idxs
            .iter()
            .copied()
            .filter(|&i| ocurrencias[i].pagina % 2 == 1)
            .collect();
        let may_paridad = |xs: &[usize]| -> Option<(&'static str, usize)> {
            let mut c: HashMap<&str, usize> = HashMap::new();
            for &i in xs {
                *c.entry(ocurrencias[i].cubo).or_default() += 1;
            }
            c.iter()
                .max_by_key(|(_, n)| **n)
                .map(|(cubo, n)| (*cubo, *n))
        };
        let alterna = if impares.len() >= 3 && pares.len() >= 3 {
            if let (Some((c_impar, n_impar)), Some((c_par, n_par))) =
                (may_paridad(&impares), may_paridad(&pares))
            {
                c_impar != c_par
                    && (n_impar as f32) >= impares.len() as f32 * UMBRAL_ALINEACION
                    && (n_par as f32) >= pares.len() as f32 * UMBRAL_ALINEACION
            } else {
                false
            }
        } else {
            false
        };
        if alterna {
            let (c_impar, _) = may_paridad(&impares).unwrap();
            let (c_par, _) = may_paridad(&pares).unwrap();
            alineacion = c_impar.to_string();
            alineacion_par = Some(c_par.to_string());
        } else {
            let mut conteo: HashMap<&str, usize> = HashMap::new();
            for &i in &idxs {
                *conteo.entry(ocurrencias[i].cubo).or_default() += 1;
            }
            let (cubo_may, n_may) = conteo
                .iter()
                .max_by_key(|(_, c)| **c)
                .map(|(c, n)| (*c, *n))
                .unwrap_or(("left", 0));
            if (n_may as f32) < idxs.len() as f32 * UMBRAL_ALINEACION {
                continue;
            }
            alineacion = cubo_may.to_string();
        }
        // Representante: la aparición de la primera página.
        let rep = &ocurrencias[idxs[0]];
        let partes = partes_de(&rep.linea, &rep.texto, &rep.huecos);
        if partes.is_empty() {
            continue;
        }
        let segmento = SegmentoRepetido {
            partes,
            alineacion,
            alineacion_par,
            en_primera: idxs.iter().any(|&i| ocurrencias[i].pagina == 0),
            paginas: idxs.len(),
            y_mediana: y_med,
        };
        let lista = match zona {
            Zona::Encabezado => &mut resultado.encabezado,
            Zona::Pie => &mut resultado.pie,
        };
        lista.push(segmento);
    }
    // Máximo 3 líneas por zona, las de más páginas; se emiten en
    // orden vertical (v0.63, R33: con dos líneas de encabezado el
    // orden del HashMap las invertía en la parte header).
    for lista in [&mut resultado.encabezado, &mut resultado.pie] {
        lista.sort_by_key(|s| std::cmp::Reverse(s.paginas));
        lista.truncate(MAX_LINEAS_ZONA);
        lista.sort_by(|a, b| {
            a.y_mediana
                .partial_cmp(&b.y_mediana)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    resultado
}

/// Agrupa los índices de ocurrencias por (zona, plantilla).
fn agrupar_por_plantilla(ocurrencias: &[Ocurrencia]) -> HashMap<(Zona, String), Vec<usize>> {
    let mut grupos: HashMap<(Zona, String), Vec<usize>> = HashMap::new();
    for (i, o) in ocurrencias.iter().enumerate() {
        grupos
            .entry((o.zona, o.plantilla.clone()))
            .or_default()
            .push(i);
    }
    grupos
}

/// ¿El texto unido de una línea coincide con un segmento
/// detectado? El texto literal debe coincidir exacto y cada campo
/// debe caer sobre un run de dígitos (el número de esa página).
fn coincide_segmento(texto: &str, segmento: &SegmentoRepetido) -> bool {
    let mut pos = 0;
    for parte in &segmento.partes {
        match parte {
            ParteRepetida::Texto(c) => {
                if !texto[pos..].starts_with(c.texto.as_str()) {
                    return false;
                }
                pos += c.texto.len();
            }
            ParteRepetida::Pagina | ParteRepetida::TotalPaginas => {
                let resto = &texto[pos..];
                let n_digitos = resto.chars().take_while(|c| c.is_ascii_digit()).count();
                if n_digitos == 0 {
                    return false;
                }
                pos += n_digitos;
            }
        }
    }
    texto[pos..].trim().is_empty()
}

/// Marca los fragmentos de una página que pertenecen a un bloque
/// repetido detectado: misma zona, misma plantilla (texto literal
/// + dígitos donde van los campos), misma alineación (o la de
/// paridad en páginas pares) y misma posición vertical (±6 pt).
/// La reconstrucción los salta del cuerpo: ya viven en la parte
/// header/footer del Word.
pub(crate) fn marcar_repetidos(
    fragmentos: &[Fragmento],
    pagina: &PaginaExtraida,
    repetidos: &RepetidosDetectados,
) -> Vec<bool> {
    let mut mascara = vec![false; fragmentos.len()];
    if repetidos.encabezado.is_empty() && repetidos.pie.is_empty() {
        return mascara;
    }
    let es_slug: Vec<bool> = (0..fragmentos.len())
        .map(|i| es_marca_produccion(fragmentos, i))
        .collect();
    let limpios: Vec<(usize, Fragmento)> = fragmentos
        .iter()
        .enumerate()
        .filter(|(i, f)| !es_slug[*i] || f.artefacto.is_some())
        .map(|(i, f)| (i, f.clone()))
        .collect();
    let par = pagina.numero % 2 == 0;
    for linea in agrupar_lineas_idx(&limpios) {
        let frags: Vec<&Fragmento> = linea.fragmentos.iter().map(|(_, f)| f).collect();
        let Some(zona) = zona_linea(&frags, linea.y, pagina.alto_pt) else {
            continue;
        };
        let (texto, _) = unir_linea(&frags);
        let x0 = frags.first().map(|f| f.x).unwrap_or(0.0);
        let x1 = frags.last().map(|f| f.x + f.ancho).unwrap_or(0.0);
        let cubo = cubo_alineacion(x0, x1, pagina.ancho_pt);
        let lista = match zona {
            Zona::Encabezado => &repetidos.encabezado,
            Zona::Pie => &repetidos.pie,
        };
        for seg in lista {
            let cubo_esperado = if par {
                seg.alineacion_par.as_deref().unwrap_or(&seg.alineacion)
            } else {
                &seg.alineacion
            };
            if cubo != cubo_esperado {
                continue;
            }
            if (linea.y - seg.y_mediana).abs() > TOLERANCIA_Y_PT {
                continue;
            }
            if coincide_segmento(&texto, seg) {
                for (i, _) in &linea.fragmentos {
                    mascara[*i] = true;
                }
                break;
            }
        }
    }
    mascara
}

#[cfg(test)]
mod pruebas_encabezado_pie {
    use super::*;
    use crate::pdf_entrada::PaginaExtraida;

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
            artefacto: None,
            glifos_x: Vec::new(),
        }
    }

    fn pagina(numero: u32, fragmentos: Vec<Fragmento>) -> PaginaExtraida {
        PaginaExtraida {
            numero,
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

    /// Tres páginas con el mismo pie "Amaranto · Análisis N".
    fn tres_paginas_pie() -> Vec<PaginaExtraida> {
        (1..=3)
            .map(|n| {
                pagina(
                    n,
                    vec![
                        fragmento("Cuerpo de la página", 72.0, 200.0, 10.0, 120.0),
                        fragmento(
                            &format!("Amaranto · Análisis {}", n),
                            200.0,
                            770.0,
                            9.0,
                            150.0,
                        ),
                    ],
                )
            })
            .collect()
    }

    #[test]
    fn pie_con_numero_se_detecta_con_campo() {
        let paginas = tres_paginas_pie();
        let rep = detectar_repetidos(&paginas);
        assert!(rep.encabezado.is_empty());
        assert_eq!(rep.pie.len(), 1);
        let seg = &rep.pie[0];
        assert_eq!(seg.paginas, 3);
        assert!(seg.en_primera);
        assert_eq!(seg.alineacion, "center");
        assert_eq!(seg.partes.len(), 2);
        match &seg.partes[0] {
            ParteRepetida::Texto(c) => assert_eq!(c.texto, "Amaranto · Análisis "),
            _ => panic!("la primera parte debe ser texto"),
        }
        assert!(matches!(seg.partes[1], ParteRepetida::Pagina));
    }

    #[test]
    fn pagina_de_total_se_detecta_con_dos_campos() {
        let paginas: Vec<PaginaExtraida> = (1..=4)
            .map(|n| {
                pagina(
                    n,
                    vec![fragmento(
                        &format!("Página {} de 4", n),
                        250.0,
                        770.0,
                        9.0,
                        80.0,
                    )],
                )
            })
            .collect();
        let rep = detectar_repetidos(&paginas);
        assert_eq!(rep.pie.len(), 1);
        let seg = &rep.pie[0];
        assert_eq!(seg.partes.len(), 4);
        assert!(matches!(seg.partes[1], ParteRepetida::Pagina));
        assert!(matches!(seg.partes[3], ParteRepetida::TotalPaginas));
    }

    #[test]
    fn numero_constante_queda_literal() {
        // "Informe 2026" en todas las páginas: el número no cambia,
        // así que no es un número de página: se detecta como texto.
        let paginas: Vec<PaginaExtraida> = (1..=3)
            .map(|n| {
                pagina(
                    n,
                    vec![fragmento("Informe 2026", 250.0, 770.0, 9.0, 80.0)],
                )
            })
            .collect();
        let rep = detectar_repetidos(&paginas);
        assert_eq!(rep.pie.len(), 1);
        assert!(rep.pie[0]
            .partes
            .iter()
            .all(|p| matches!(p, ParteRepetida::Texto(_))));
    }

    #[test]
    fn una_sola_pagina_no_se_detecta() {
        let mut paginas = tres_paginas_pie();
        // El pie solo está en la primera página.
        paginas[1].fragmentos.retain(|f| f.y < 700.0);
        paginas[2].fragmentos.retain(|f| f.y < 700.0);
        let rep = detectar_repetidos(&paginas);
        assert!(rep.pie.is_empty());
    }

    #[test]
    fn texto_que_cambia_no_se_detecta() {
        let paginas: Vec<PaginaExtraida> = (1..=3)
            .map(|n| {
                pagina(
                    n,
                    vec![fragmento(
                        &format!("Capítulo {}", n),
                        250.0,
                        770.0,
                        9.0,
                        80.0,
                    )],
                )
            })
            .collect();
        // "Capítulo N" con N = 1, 2, 3: el número crece +1 por
        // página, así que se detecta como campo PAGE (es
        // indistinguible de un folio). Lo que NO se detecta es un
        // texto que cambia sin seguir el folio:
        let paginas2: Vec<PaginaExtraida> = ["Uno", "Dos", "Tres"]
            .iter()
            .enumerate()
            .map(|(i, t)| {
                pagina(
                    i as u32 + 1,
                    vec![fragmento(t, 250.0, 770.0, 9.0, 40.0)],
                )
            })
            .collect();
        let rep = detectar_repetidos(&paginas2);
        assert!(rep.pie.is_empty());
        // Y el caso "Capítulo N" sí se detecta (con campo).
        let rep = detectar_repetidos(&paginas);
        assert_eq!(rep.pie.len(), 1);
    }

    #[test]
    fn encabezado_ausente_en_primera() {
        // Encabezado en las páginas 2-5, no en la 1.
        let paginas: Vec<PaginaExtraida> = (1..=5)
            .map(|n| {
                let mut frags = vec![fragmento("Cuerpo", 72.0, 200.0, 10.0, 50.0)];
                if n > 1 {
                    frags.push(fragmento("Informe anual", 250.0, 30.0, 9.0, 80.0));
                }
                pagina(n, frags)
            })
            .collect();
        let rep = detectar_repetidos(&paginas);
        assert_eq!(rep.encabezado.len(), 1);
        assert!(!rep.encabezado[0].en_primera);
        assert_eq!(rep.encabezado[0].paginas, 4);
    }

    #[test]
    fn paridad_alterna_la_alineacion() {
        // Encabezado a la izquierda en impares, a la derecha en pares.
        let paginas: Vec<PaginaExtraida> = (1..=6)
            .map(|n| {
                let x = if n % 2 == 1 { 72.0 } else { 450.0 };
                pagina(n, vec![fragmento("Guía del curso", x, 30.0, 9.0, 90.0)])
            })
            .collect();
        let rep = detectar_repetidos(&paginas);
        assert_eq!(rep.encabezado.len(), 1);
        assert_eq!(rep.encabezado[0].alineacion, "left");
        assert_eq!(rep.encabezado[0].alineacion_par.as_deref(), Some("right"));
    }

    #[test]
    fn marcar_suprime_el_pie_y_no_el_cuerpo() {
        let paginas = tres_paginas_pie();
        let rep = detectar_repetidos(&paginas);
        assert_eq!(rep.pie.len(), 1);
        let mascara = marcar_repetidos(&paginas[1].fragmentos, &paginas[1], &rep);
        assert_eq!(mascara.len(), 2);
        assert!(!mascara[0], "el cuerpo no se marca");
        assert!(mascara[1], "el pie se marca");
    }

    /// Página tabloide (792×1224) con encabezado corrido profundo
    /// (y=176, fuera de la zona fija de 60 pt) y fila de encabezado
    /// de tabla repetida a y=227 (R33).
    fn paginas_tabloide() -> Vec<PaginaExtraida> {
        (1..=4)
            .map(|n| {
                let mut p = pagina(
                    n,
                    vec![
                        fragmento("PADRÓN OFICIAL", 300.0, 176.0, 14.0, 190.0),
                        fragmento("NÚMERO NOMBRE", 60.0, 227.0, 12.0, 300.0),
                        fragmento(&format!("Persona {}", n), 60.0, 260.0, 12.0, 200.0),
                    ],
                );
                p.ancho_pt = 792.0;
                p.alto_pt = 1224.0;
                p
            })
            .collect()
    }

    #[test]
    fn r33_encabezado_profundo_en_pagina_grande_se_detecta() {
        // En tabloide la zona escala (16% de 1224 = 196): el
        // encabezado a y=176 entra; la fila de tabla a y=227 no.
        let paginas = paginas_tabloide();
        let rep = detectar_repetidos(&paginas);
        assert_eq!(rep.encabezado.len(), 1, "solo el encabezado corrido");
        assert_eq!(rep.encabezado[0].paginas, 4);
        let mascara = marcar_repetidos(&paginas[1].fragmentos, &paginas[1], &rep);
        assert!(mascara[0], "el encabezado se suprime del cuerpo");
        assert!(!mascara[1], "la fila de tabla no se suprime");
        assert!(!mascara[2], "el cuerpo no se suprime");
    }

    #[test]
    fn r33_en_carta_la_zona_no_cambia() {
        // La misma y=176 en carta sigue siendo cuerpo: la zona
        // fija de 60 pt no se mueve para carta/A4.
        let paginas: Vec<PaginaExtraida> = (1..=4)
            .map(|n| {
                pagina(
                    n,
                    vec![
                        fragmento("PADRÓN OFICIAL", 200.0, 176.0, 14.0, 190.0),
                        fragmento(&format!("Persona {}", n), 60.0, 260.0, 12.0, 200.0),
                    ],
                )
            })
            .collect();
        let rep = detectar_repetidos(&paginas);
        assert!(rep.encabezado.is_empty());
        assert!(rep.pie.is_empty());
    }

    #[test]
    fn r135_encabezado_declarado_profundo_se_detecta() {
        // (v0.87, R135) Encabezado declarado por el productor a
        // y=120, fuera de la zona de 60 pt de carta: la declaración
        // manda sobre la posición y se levanta a la parte header.
        // Sin marca, la misma línea es cuerpo (r33_en_carta).
        let paginas: Vec<PaginaExtraida> = (1..=3)
            .map(|n| {
                let mut enc = fragmento("Informe anual de resultados", 72.0, 120.0, 11.0, 200.0);
                enc.artefacto = Some(ClaseArtefacto::Encabezado);
                pagina(
                    n,
                    vec![
                        enc,
                        fragmento(&format!("Cuerpo {}", n), 72.0, 260.0, 12.0, 120.0),
                    ],
                )
            })
            .collect();
        let rep = detectar_repetidos(&paginas);
        assert_eq!(rep.encabezado.len(), 1);
        assert!(rep.pie.is_empty());
        let mascara = marcar_repetidos(&paginas[0].fragmentos, &paginas[0], &rep);
        assert!(mascara[0]);
        assert!(!mascara[1]);
    }

    #[test]
    fn buscar_huecos_casos() {
        assert_eq!(buscar_huecos("Página 3 de 12").len(), 2);
        assert_eq!(buscar_huecos("6 / 14").len(), 2);
        assert_eq!(buscar_huecos("6/14").len(), 2);
        assert_eq!(buscar_huecos("Amaranto 6").len(), 1);
        assert_eq!(buscar_huecos("6 Amaranto").len(), 1);
        assert_eq!(buscar_huecos("Informe anual").len(), 0);
        assert_eq!(buscar_huecos("6").len(), 0);
    }
}
