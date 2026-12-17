//! Reconstruccion tablas (v0.41, punto 5).
//!
//! Código movido sin cambios desde src/reconstruccion.rs; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use std::collections::HashSet;
use crate::lineas::{Linea, agrupar_lineas, racimos, segmentos_de_linea};
use crate::reconstruccion_figuras::es_folio_pagina;
use crate::reconstruccion_listas::EstadoListas;
use crate::reconstruccion_listas::es_inicio_referencia_texto;
use crate::reconstruccion_parrafos::{lineas_a_parrafos, tamano_cuerpo_pagina};
use crate::reconstruccion_parrafos::{fondo_valido_para_texto, sombreado_de_area, texto_y_color};
use crate::config::{Config, ModoSalida};
use crate::documento_logico::{
    AlineacionCelda, Bloque, BordeMedido, BordesMedidos, Celda, DocumentoSalida, Medio,
    ParrafoTexto, ReporteReconstruccion, VMerge,
};
use crate::pdf_entrada::FormatoImagen;
use crate::pdf_entrada::Fragmento;
use crate::lineas::Corrida;
use crate::reconstruccion_parrafos::{bloque_dos_columnas, guion_final_partido, sublineas_de_linea};

/// (v0.61, R18) Una lista de referencias ([n] al inicio de renglón)
/// no es una tabla: cada entrada es un párrafo con sangría francesa.
/// Se detecta por ≥3 marcadores «[dígitos]» al inicio de segmento —
/// una línea de dos columnas lleva dos marcadores, así que se
/// cuentan los segmentos, no las líneas. En una tabla real los
/// corchetes numerados no inician renglones enteros.
fn es_lista_referencias(region: &[Linea], config: &Config) -> bool {
    let mut n = 0usize;
    for linea in region {
        for (_x, frags) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
            let t: String = frags.iter().map(|f| f.texto.as_str()).collect();
            if es_inicio_referencia_texto(&t) {
                n += 1;
            }
        }
    }
    n >= 3
}

/// (v0.70, R54) Bloque centrado sin rejilla (autores y afiliaciones
/// de portada, créditos, dedicatorias): «si cada renglón está
/// centrado en la página, los inicios de segmento no se alinean en
/// columnas con soporte y no hay rejilla dibujada, no es una tabla:
/// es un bloque de párrafos centrados». El bloque de autores de un
/// paper son renglones centrados de nombres cortos separados por
/// huecos; el detector veía 13 «columnas» con soporte 1 y lo
/// convertía en tabla dispersa. Una tabla real alinea inicios
/// (soporte alto en la mayoría de racimos), comparte borde
/// izquierdo entre filas o trae rejilla dibujada; un bloque
/// centrado varía su borde izquierdo renglón a renglón porque cada
/// renglón se centra según su propio ancho. Guardas: pocos
/// renglones, segmentos cortos, nada de datos numéricos en masa.
fn es_bloque_centrado_sin_rejilla(
    region: &[Linea],
    usadas: &[f32],
    soporte: &[usize],
    ancho_pagina: f32,
    reglas: &[crate::pdf_entrada::ReglaHorizontal],
    reglas_v: &[crate::pdf_entrada::ReglaVertical],
    config: &Config,
) -> bool {
    if region.len() < 3 || region.len() > 12 || usadas.len() < 4 {
        return false;
    }
    // Soporte débil: casi ningún racimo se repite entre renglones.
    let fuertes = soporte.iter().filter(|s| **s >= 3).count();
    let max_soporte = soporte.iter().copied().max().unwrap_or(0);
    if fuertes * 4 > usadas.len() || max_soporte > (region.len() / 2).max(2) {
        return false;
    }
    let x0 = region
        .iter()
        .flat_map(|l| l.fragmentos.iter().map(|f| f.x))
        .fold(f32::INFINITY, f32::min);
    let x1 = region
        .iter()
        .flat_map(|l| l.fragmentos.iter().map(|f| f.x + f.ancho))
        .fold(0.0f32, f32::max);
    let y0 = region.first().map(|l| l.y).unwrap_or(0.0);
    let y1 = region.last().map(|l| l.y).unwrap_or(0.0);
    // Rejilla dibujada que cruza el bloque: es tabla de verdad.
    let ancho = (x1 - x0).max(1.0);
    let alto = (y1 - y0).max(1.0);
    if reglas
        .iter()
        .any(|r| r.y >= y0 - 6.0 && r.y <= y1 + 6.0 && r.x1 - r.x0 >= 0.5 * ancho)
    {
        return false;
    }
    // La vertical debe SOLAPAR el bloque en y: el separador de
    // columnas del cuerpo que sigue debajo no es rejilla de este
    // bloque (portada: separador desde y=219, autores hasta y=202).
    if reglas_v.iter().any(|r| {
        r.x >= x0 - 6.0
            && r.x <= x1 + 6.0
            && r.y1.min(y1) - r.y0.max(y0) >= 0.5 * alto
    }) {
        return false;
    }
    // Renglones centrados en la página, con borde izquierdo variable
    // y segmentos cortos (nombres, no celdas de datos).
    let centro = ancho_pagina / 2.0;
    let mut centrados = 0usize;
    let mut bordes_izq: Vec<f32> = Vec::new();
    let mut segmentos = 0usize;
    let mut numericos = 0usize;
    let mut palabras_seg: Vec<usize> = Vec::new();
    for linea in region {
        let lx0 = linea
            .fragmentos
            .iter()
            .map(|f| f.x)
            .fold(f32::INFINITY, f32::min);
        let lx1 = linea
            .fragmentos
            .iter()
            .map(|f| f.x + f.ancho)
            .fold(0.0f32, f32::max);
        if ((lx0 + lx1) / 2.0 - centro).abs() <= 0.06 * ancho_pagina {
            centrados += 1;
        }
        bordes_izq.push(lx0);
        for (_x, frags) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
            let t: String = frags.iter().map(|f| f.texto.as_str()).collect();
            let t = t.trim();
            if t.is_empty() {
                continue;
            }
            // Flechas o símbolos de diagrama: es un esquema (árbol
            // genealógico, organigrama), no un bloque de autores; sus
            // cajas centradas de nombres sí son estructura tabular.
            if t.chars().any(|c| {
                matches!(c, '→' | '←' | '↓' | '↑' | '⇒' | '⇐' | '↔' | '↕' | '│' | '─' | '├' | '└')
            }) {
                return false;
            }
            segmentos += 1;
            palabras_seg.push(t.split_whitespace().count());
            let limpio: String = t
                .chars()
                .filter(|c| !matches!(c, '%' | ',' | '.' | '-' | '+' | '(' | ')'))
                .collect();
            // (v0.79, R97) Un superíndice de afiliación no es un
            // dato numérico: qué pasa — la cadena de desplazados
            // (R93) deja el dígito elevado como segmento propio y
            // se contaba como celda numérica, rompiendo la guarda
            // de bloque de autores centrado y creando una tabla
            // espuria. Solo cuenta si algún fragmento va sin
            // desplazamiento (en la línea base).
            if !limpio.is_empty()
                && limpio.chars().all(|c| c.is_ascii_digit())
                && frags.iter().any(|f| f.desplazamiento == 0.0)
            {
                numericos += 1;
            }
        }
    }
    // Al menos la mitad de renglones centrados: los renglones de
    // superíndices de afiliación se centran sobre los nombres, no
    // sobre la página, y desplazan su centro (autores: 4 de 7).
    if centrados * 2 < region.len() {
        return false;
    }
    let izq_min = bordes_izq.iter().copied().fold(f32::INFINITY, f32::min);
    let izq_max = bordes_izq.iter().copied().fold(0.0f32, f32::max);
    if izq_max - izq_min < 30.0 {
        return false;
    }
    if segmentos < region.len() * 2 {
        return false;
    }
    palabras_seg.sort_unstable();
    let mediana = palabras_seg.get(palabras_seg.len() / 2).copied().unwrap_or(0);
    if mediana > 4 || numericos * 10 > segmentos * 3 {
        return false;
    }
    true
}

/// (v0.61, R18) Parte una lista de referencias en sus columnas de
/// página (izquierda y derecha), para emitirla como texto corrido y
/// no como tabla. Las columnas se fijan por las x de los marcadores
/// «[n]» (el inicio de cada entrada); las continuaciones, sangradas
/// ~15 pt, caen en su columna por cercanía (ver lineas_de_columna).
/// Sin dos columnas de marcadores (una sola columna) devuelve None.
fn columnas_referencias(region: &[Linea], config: &Config) -> Option<Vec<Vec<Linea>>> {
    let mut xs: Vec<f32> = Vec::new();
    for linea in region {
        for (x_ini, frags) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
            let t: String = frags.iter().map(|f| f.texto.as_str()).collect();
            if es_inicio_referencia_texto(&t) {
                xs.push(x_ini);
            }
        }
    }
    let usadas = racimos(xs, 6.0);
    if usadas.len() < 2 {
        return None;
    }
    let mut cols: Vec<Vec<Linea>> = Vec::new();
    for k in 0..usadas.len() {
        let ls = lineas_de_columna(region, &usadas, k, config);
        if !ls.is_empty() {
            cols.push(ls);
        }
    }
    if cols.len() >= 2 {
        Some(cols)
    } else {
        None
    }
}

/// Intenta convertir una región de líneas en una tabla.
/// Devuelve None si la región no es una tabla fiable.
/// Une las líneas envueltas de una celda en un solo párrafo: si el
/// texto de dos líneas consecutivas, unido con un espacio, no cabe en
/// el ancho útil de la celda, el salto de línea del PDF es un
/// envolvimiento del mismo párrafo (la celda es angosta), no un
/// párrafo distinto. Condiciones: ambas líneas con texto (una línea
/// vacía es un párrafo vacío y corta el grupo), hueco de renglón
/// (0.7×–1.6× el tamaño) y texto unido más ancho que la celda útil
/// (ancho de celda menos 10 pt de márgenes). Las líneas que no se
/// unen quedan como párrafos separados (p. ej. las firmas, cuyas dos
/// líneas caben en la celda).
pub(crate) fn unir_lineas_envueltas(celda: &mut Celda, ancho_celda: f32) {
    let ancho_util = (ancho_celda - 10.0).max(12.0);
    let con_texto = |l: &[Corrida]| l.iter().any(|c| !c.texto.trim().is_empty());
    let mut i = 0usize;
    // Ancho acumulado del párrafo en curso (texto unido con espacios).
    let mut ancho_acum = 0.0f32;
    while i + 1 < celda.lineas.len() {
        if !con_texto(&celda.lineas[i]) || !con_texto(&celda.lineas[i + 1]) {
            // Línea vacía: corta el grupo; el párrafo en curso termina.
            i += 1;
            ancho_acum = 0.0;
            continue;
        }
        let tam = celda.lineas[i]
            .iter()
            .map(|c| c.tamano)
            .fold(0.0f32, f32::max)
            .max(6.0);
        let hueco = celda.lineas_y[i + 1] - celda.lineas_y[i];
        let hueco_renglon = hueco >= 0.7 * tam && hueco <= 1.6 * tam;
        let ancho_linea = |k: usize| -> f32 {
            let (x0, x1) = celda.lineas_x[k];
            (x1 - x0).max(0.0)
        };
        if ancho_acum <= 0.0 {
            ancho_acum = ancho_linea(i);
        }
        let unido = ancho_acum + 0.28 * tam + ancho_linea(i + 1);
        if hueco_renglon && unido > ancho_util {
            // Fusionar la línea i+1 en la i, con un espacio entre medias.
            // Si la primera corrida de la línea que se une tiene el mismo
            // formato que la última de la actual, se funde el texto en
            // una sola corrida (si no, quedarían dos runs idénticos).
            // Palabra partida por guión al final del renglón (v0.16):
            // si la línea actual termina en '-' y la siguiente empieza
            // por minúscula, es la misma palabra: se quita el guion y
            // se pega sin espacio, en vez del espacio habitual.
            let fin_actual = celda.lineas[i]
                .iter()
                .rev()
                .find(|c| !c.texto.is_empty())
                .map(|c| c.texto.as_str())
                .unwrap_or("");
            let inicio_sig = celda.lineas[i + 1]
                .iter()
                .find(|c| !c.texto.is_empty())
                .map(|c| c.texto.as_str())
                .unwrap_or("");
            let guion = guion_final_partido(fin_actual, inicio_sig);
            let mut sig = celda.lineas.remove(i + 1);
            let mismo_formato = match (celda.lineas[i].last(), sig.first()) {
                (Some(a), Some(b)) => {
                    a.negrita == b.negrita
                        && a.cursiva == b.cursiva
                        && (a.tamano - b.tamano).abs() < 0.5
                        && a.fuente == b.fuente
                        && a.color == b.color
                        && a.enlace == b.enlace
                        && a.nota_pie.is_none()
                        && b.nota_pie.is_none()
                }
                _ => false,
            };
            if mismo_formato {
                let mut primera = sig.remove(0);
                if guion {
                    if let Some(u) = celda.lineas[i]
                        .iter_mut()
                        .rev()
                        .find(|c| !c.texto.is_empty())
                    {
                        u.texto.pop();
                    }
                } else if let Some(ult) = celda.lineas[i].last_mut() {
                    if !ult.texto.is_empty() && !ult.texto.ends_with(' ') {
                        ult.texto.push(' ');
                    }
                }
                if let Some(ult) = celda.lineas[i].last_mut() {
                    ult.texto.push_str(&primera.texto);
                }
                let _ = &mut primera;
            } else if guion {
                if let Some(u) = celda.lineas[i]
                    .iter_mut()
                    .rev()
                    .find(|c| !c.texto.is_empty())
                {
                    u.texto.pop();
                }
            } else if let Some(ult) = celda.lineas[i].last_mut() {
                if !ult.texto.is_empty() && !ult.texto.ends_with(' ') {
                    ult.texto.push(' ');
                }
            }
            celda.lineas[i].append(&mut sig);
            let (x0a, x1a) = celda.lineas_x[i];
            let (x0b, x1b) = celda.lineas_x[i + 1];
            celda.lineas_x[i] = (x0a.min(x0b), x1a.max(x1b));
            celda.lineas_x.remove(i + 1);
            celda.lineas_y.remove(i + 1);
            ancho_acum = unido;
            // No se avanza i: la línea fusionada puede unirse con la
            // siguiente (párrafo envuelto en 3 líneas).
        } else {
            i += 1;
            ancho_acum = 0.0;
        }
    }
}

/// Índice del racimo más cercano a x (asignación por cercanía, no por
/// ventana fija: tras fusionar, el centro del racimo queda lejos de
/// algunos de sus segmentos y la ventana de 6 pt los perdería).
pub(crate) fn racimo_cercano(usadas: &[f32], x: f32) -> usize {
    let mut mejor = 0usize;
    let mut mejor_d = f32::INFINITY;
    for (k, c) in usadas.iter().enumerate() {
        let d = (x - *c).abs();
        if d < mejor_d {
            mejor_d = d;
            mejor = k;
        }
    }
    mejor
}

/// Fusiona racimos débiles en uno fuerte cercano: las palabras del
/// encabezado, centradas, empiezan desplazadas respecto a los datos
/// y crean columnas fantasma (p. ej. "LENGUAJE" a 297 frente a los
/// datos a 318.5). Un racimo con poco soporte (aparece en 1-2 líneas)
/// que está a menos de 28 pt de otro con 3× su soporte es el mismo
/// comienzo de columna desplazado, no una columna real.
pub(crate) fn fusionar_debiles(usadas: &mut Vec<f32>, soporte: &mut Vec<usize>) {
    loop {
        // Racimo débil con un fuerte cercano.
        let mut fusion: Option<(usize, usize)> = None;
        for i in 0..usadas.len() {
            if soporte[i] > 2 {
                continue;
            }
            let mut mejor: Option<(usize, f32)> = None;
            for j in 0..usadas.len() {
                if i == j || soporte[j] < 3 * soporte[i].max(1) {
                    continue;
                }
                let d = (usadas[i] - usadas[j]).abs();
                if d <= 28.0 && mejor.map(|(_, dm)| d < dm).unwrap_or(true) {
                    mejor = Some((j, d));
                }
            }
            if let Some((j, _)) = mejor {
                fusion = Some((i, j));
                break;
            }
        }
        match fusion {
            None => break,
            Some((i, j)) => {
                // Promedio ponderado por soporte; el débil desaparece.
                let si = soporte[i] as f32;
                let sj = soporte[j] as f32;
                usadas[j] = (usadas[j] * sj + usadas[i] * si) / (sj + si);
                soporte[j] += soporte[i];
                usadas.remove(i);
                soporte.remove(i);
            }
        }
    }
}

/// Lo que una región de líneas con 2+ columnas resulta ser (v0.20).
pub(crate) enum DestinoRegion {
    /// Tabla real: el bloque ya construido.
    Tabla(Bloque),
    /// Texto corrido en columnas (v0.20): las líneas de cada columna
    /// en orden de lectura (de izquierda a derecha), para emitirlas
    /// como párrafos y no como tabla.
    Columnas(Vec<Vec<Linea>>),
    /// Ni tabla ni columnas: la región se degrada a párrafos en el
    /// orden de sus líneas.
    Ninguna,
}

/// Contadores de rechazo de texto_en_columnas (v0.22, diagnóstico):
/// [pocas líneas (<8), más de 3 racimos, columnas de pie (v0.51:
/// todas empiezan por «Figura N.»), pocos pares (<6), ratio global
/// < 0.5, columna principal < 0.4]. Siguen el patrón de
/// CARACTERES_SANEADOS: se leen con tomar_rechazos_columnas tras
/// convertir.
pub(crate) static RECHAZOS_COLUMNAS: [std::sync::atomic::AtomicUsize; 6] = [
    std::sync::atomic::AtomicUsize::new(0),
    std::sync::atomic::AtomicUsize::new(0),
    std::sync::atomic::AtomicUsize::new(0),
    std::sync::atomic::AtomicUsize::new(0),
    std::sync::atomic::AtomicUsize::new(0),
    std::sync::atomic::AtomicUsize::new(0),
];

/// Rechazos de texto_en_columnas de la última conversión (y resetea
/// los contadores). Índices: 0 pocas líneas, 1 sin columna con flujo,
/// 2 columnas de pie (todas empiezan por «Figura N.»), 3 pocos pares,
/// 4 ratio bajo, 5 columna con flujo baja.
pub fn tomar_rechazos_columnas() -> [usize; 6] {
    let mut out = [0usize; 6];
    for (i, c) in RECHAZOS_COLUMNAS.iter().enumerate() {
        out[i] = c.swap(0, std::sync::atomic::Ordering::Relaxed);
    }
    out
}

pub(crate) fn rechazar_columnas(i: usize) -> Option<Vec<Vec<Linea>>> {
    RECHAZOS_COLUMNAS[i].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    None
}

/// Fusión de racimos solo para el veredicto de texto en columnas
/// (v0.22): no toca la geometría de la tabla. Un racimo con poco
/// soporte (6 líneas o menos) pegado a otro fuerte (3× su soporte, a
/// menos de 28 pt) es el mismo comienzo de columna desplazado; y uno
/// a menos de 15 pt de otro con igual o más soporte es la misma
/// columna (líneas sangradas, encabezados centrados). Sin ella, la
/// columna se parte en dos y sus líneas salen desordenadas. Devuelve
/// racimos y soportes nuevos.
pub(crate) fn fusionar_para_columnas(usadas: &[f32], soporte: &[usize]) -> (Vec<f32>, Vec<usize>) {
    let mut usadas = usadas.to_vec();
    let mut soporte = soporte.to_vec();
    loop {
        let mut fusion: Option<(usize, usize)> = None;
        for i in 0..usadas.len() {
            if soporte[i] > 6 {
                continue;
            }
            let mut mejor: Option<(usize, f32)> = None;
            for j in 0..usadas.len() {
                if i == j {
                    continue;
                }
                let d = (usadas[i] - usadas[j]).abs();
                let cerca_fuerte = d <= 28.0 && soporte[j] >= 3 * soporte[i].max(1);
                let pegado = d <= 15.0 && soporte[j] >= soporte[i];
                if (cerca_fuerte || pegado) && mejor.map(|(_, dm)| d < dm).unwrap_or(true) {
                    mejor = Some((j, d));
                }
            }
            if let Some((j, _)) = mejor {
                fusion = Some((i, j));
                break;
            }
        }
        match fusion {
            None => break,
            Some((i, j)) => {
                let si = soporte[i] as f32;
                let sj = soporte[j] as f32;
                usadas[j] = (usadas[j] * sj + usadas[i] * si) / (sj + si);
                soporte[j] += soporte[i];
                usadas.remove(i);
                soporte.remove(i);
            }
        }
    }
    (usadas, soporte)
}

/// ¿Es esta región texto corrido a dos columnas, no una tabla? (v0.20;
/// criterios relajados en v0.22)
/// En un libro a dos columnas, cada columna fluye: la frase de una
/// línea continúa en la siguiente de la misma columna (la línea no
/// termina en punto y la siguiente empieza en minúscula). En una tabla
/// real, cada fila es un dato independiente: la celda termina el dato
/// y la siguiente empieza en mayúscula o número. Se mide por columna:
/// pares de segmentos consecutivos de la misma columna que continúan
/// la frase. Umbral 0.5 global (las tablas reales miden 0.00; el
/// Cosmos, 0.74-1.00), con al menos 6 pares (4 en regiones cortas),
/// y cada columna con flujo y 4+ pares debe medir al menos 0.4 (una
/// columna de definiciones largas no convierte una tabla real en
/// texto). Columna con flujo: con segmentos en al menos el 40% de las
/// líneas; basta una (una región que es casi toda una columna de
/// texto más una leyenda no es una tabla). Las demás columnas
/// (leyendas de figura, rótulos) salen como párrafos propios, en su
/// orden, sin condicionar el veredicto. No hay límite de racimos: una
/// leyenda fragmentada en varios inicios no bloquea el veredicto; los
/// pares y el ratio lo protegen. Devuelve las líneas de cada columna
/// (de izquierda a derecha) si es texto en columnas.
/// Rango horizontal (x0, x1) de una columna de líneas, en puntos.
/// (v0.31) Sirve para medir el hueco entre dos columnas de texto.
pub(crate) fn rango_x_columna(col: &[Linea]) -> (f32, f32) {
    let x0 = col
        .iter()
        .flat_map(|l| l.fragmentos.iter().map(|f| f.x))
        .fold(f32::INFINITY, f32::min);
    let x1 = col
        .iter()
        .flat_map(|l| l.fragmentos.iter().map(|f| f.x + f.ancho))
        .fold(0.0f32, f32::max);
    (x0, x1)
}

/// Hueco entre dos columnas de texto, en puntos (v0.31): la distancia
/// entre el borde derecho de la primera y el borde izquierdo de la
/// segunda. 18 pt por defecto (el del libro: ~19 pt medidos); se
/// limita a 12..36 pt para que un hueco anómalo no deforme la sección.
pub(crate) fn hueco_entre_columnas(col1: &[Linea], col2: &[Linea]) -> f32 {
    let (_, x1) = rango_x_columna(col1);
    let (x0, _) = rango_x_columna(col2);
    if x0.is_finite() && x1 > 0.0 {
        (x0 - x1).clamp(12.0, 36.0)
    } else {
        18.0
    }
}

/// (v0.82, R112) Bandas de columna del cuerpo a nivel página: qué
/// pasa — en una página a dos columnas escalonadas (una figura
/// ocupa el arranque de una columna y la otra empieza arriba), la
/// región mezcla rótulos de la figura, ecuaciones centradas y
/// segmentos interiores de renglón justificado, y los inicios de
/// segmento se parten en 5 racimos: el cuerpo salía como 5
/// «columnas» apiladas a todo lo ancho, con el orden roto y altura
/// de más. Por qué la banda es general: la columna del cuerpo se
/// reconoce a nivel página por sus inicios de segmento: un
/// racimo de inicios con apoyo fuerte (≥8 segmentos,
/// vano ≥80 pt) cuyo primer segmento mide entre el 22% y el 55%
/// del ancho de página es una banda de cuerpo; los racimos que se
/// solapan (sangría de párrafo dentro de la misma banda) se unen
/// quedándose el de más apoyo. Solo 2-3 bandas que cubren la
/// página de lado a lado cuentan; si no, no hay bandas y nada
/// cambia.
pub(crate) fn bandas_columnas_pagina(
    lineas: &[Linea],
    ancho_pagina: f32,
    config: &Config,
) -> Vec<(f32, f32)> {
    if ancho_pagina <= 0.0 || lineas.len() < 16 {
        return Vec::new();
    }
    // Inicios de SEGMENTO, no de renglón: un renglón alineado trae
    // las dos columnas y su inicio solo marca la izquierda; la
    // derecha solo aparece como inicio de renglón cuando la
    // izquierda va escalonada. Los segmentos interiores de un
    // renglón justificado forman racimos estrechos (su fin no
    // llega al borde de la banda) y la guarda de ancho los aparta.
    let mut segmentos: Vec<(f32, f32, f32)> = Vec::new(); // (inicio, fin, y)
    for l in lineas {
        for (x_ini, frags) in segmentos_de_linea(l, config.hueco_segmento_min_pt) {
            let x_fin = frags.iter().map(|f| f.x + f.ancho).fold(0.0f32, f32::max);
            segmentos.push((x_ini, x_fin, l.y));
        }
    }
    // Racimos con ancla fija (no racimos(), cuyo centroide deriva
    // en cadena cuando los inicios se escalonan 58→67→75→83… y el
    // racimo de la columna termina centrado en 81 con soporte 5).
    let rac: Vec<f32> = {
        let mut inicios: Vec<f32> = segmentos.iter().map(|s| s.0).collect();
        inicios.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut out: Vec<f32> = Vec::new();
        for x in inicios {
            match out.last() {
                Some(ancla) if x - *ancla <= 6.0 => {}
                _ => out.push(x),
            }
        }
        out
    };
    // (inicio, fin, soporte)
    let mut fuertes: Vec<(f32, f32, usize)> = Vec::new();
    for c in rac {
        let mut fines: Vec<f32> = Vec::new();
        let mut ys: Vec<f32> = Vec::new();
        for (x_ini, x_fin, y) in &segmentos {
            if (*x_ini - c).abs() <= 6.0 {
                fines.push(*x_fin);
                ys.push(*y);
            }
        }
        if fines.len() < 8 {
            continue;
        }
        let vano = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max)
            - ys.iter().copied().fold(f32::INFINITY, f32::min);
        fines.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        // Fin mediano: el percentil alto lo inflan las filas a
        // todo lo ancho que empiezan en la misma x (una tabla
        // sobre el cuerpo hacía la banda izquierda de 495 pt).
        let fin = fines[fines.len() / 2];
        let ancho = fin - c;
        if vano >= 80.0 && ancho >= 0.22 * ancho_pagina && ancho <= 0.55 * ancho_pagina {
            fuertes.push((c, fin, fines.len()));
        }
    }
    fuertes.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    // Unión de bandas solapadas: la sangría de párrafo es un racimo
    // dentro de la misma banda, no otra columna.
    let mut bandas: Vec<(f32, f32, usize)> = Vec::new();
    for f in fuertes {
        match bandas.last_mut() {
            Some(prev) if f.0 < prev.1 - 12.0 => {
                if f.2 > prev.2 {
                    *prev = (f.0.min(prev.0), f.1.max(prev.1), f.2);
                } else {
                    prev.0 = prev.0.min(f.0);
                    prev.1 = prev.1.max(f.1);
                }
            }
            _ => bandas.push(f),
        }
    }
    if bandas.len() < 2 || bandas.len() > 3 {
        return Vec::new();
    }
    if bandas.first().map(|b| b.0).unwrap_or(0.0) > 0.25 * ancho_pagina
        || bandas.last().map(|b| b.1).unwrap_or(0.0) < 0.75 * ancho_pagina
    {
        return Vec::new();
    }
    bandas.into_iter().map(|(x0, x1, _)| (x0, x1)).collect()
}

/// (v0.82, R112) ¿A qué banda va un segmento? Por su centro contra
/// los límites entre bandas (punto medio del canal), no por
/// cercanía al inicio de columna: un segmento interior de renglón
/// justificado o una ecuación centrada empieza a mitad de su banda
/// y por cercanía caía en la banda vecina. Un segmento que cruza
/// un límite y es más ancho que una banda (renglón a todo lo
/// ancho) va por su inicio.
fn banda_de_segmento(bandas: &[(f32, f32)], x_ini: f32, x_fin: f32) -> usize {
    let ancho_banda = bandas
        .iter()
        .map(|(a, b)| b - a)
        .fold(f32::INFINITY, f32::min);
    let cruza = bandas
        .windows(2)
        .any(|w| x_ini < (w[0].1 + w[1].0) / 2.0 && x_fin > (w[0].1 + w[1].0) / 2.0);
    let x = if cruza && x_fin - x_ini > ancho_banda {
        x_ini
    } else {
        (x_ini + x_fin) / 2.0
    };
    for k in 0..bandas.len().saturating_sub(1) {
        if x < (bandas[k].1 + bandas[k + 1].0) / 2.0 {
            return k;
        }
    }
    bandas.len() - 1
}

/// (v0.82, R112) Veredicto de continuación de frase compartido por
/// el camino de racimos y el de bandas: pies en todas las columnas
/// con flujo vetan, pares mínimos, ratio global ≥0,5 y ratio por
/// columna con flujo ≥0,4. Devuelve el índice de rechazo.
fn veredicto_columnas(
    por_col: &[Vec<String>],
    con_flujo: &[usize],
    n: usize,
) -> Result<(), usize> {
    let todas_pie = !con_flujo.is_empty()
        && con_flujo.iter().all(|&k| {
            por_col[k]
                .iter()
                .find(|t| !t.trim().is_empty())
                .map(|t| es_inicio_pie(t))
                .unwrap_or(false)
        });
    if todas_pie {
        return Err(2);
    }
    let es_terminal = |t: &str| {
        t.trim_end()
            .chars()
            .last()
            .map(|c| matches!(c, '.' | '!' | '?' | ':' | ';' | '»' | '"' | '”'))
            .unwrap_or(true)
    };
    let mut pares = 0usize;
    let mut continua = 0usize;
    let mut ratio_col: Vec<Option<f32>> = vec![None; por_col.len()];
    for (k, textos) in por_col.iter().enumerate() {
        let mut p = 0usize;
        let mut c = 0usize;
        for w in textos.windows(2) {
            p += 1;
            let sig = w[1].trim_start();
            if !es_terminal(&w[0])
                && sig
                    .chars()
                    .next()
                    .map(|ch| ch.is_lowercase())
                    .unwrap_or(false)
            {
                c += 1;
            }
        }
        if p >= 4 {
            ratio_col[k] = Some(c as f32 / p as f32);
        }
        if con_flujo.contains(&k) {
            pares += p;
            continua += c;
        }
    }
    let pares_min = if n < 8 { 4 } else { 6 };
    if pares < pares_min {
        return Err(3);
    }
    if (continua as f32) < 0.5 * (pares as f32) {
        return Err(4);
    }
    for &k in con_flujo {
        if let Some(v) = ratio_col[k] {
            if v < 0.4 {
                return Err(5);
            }
        }
    }
    Ok(())
}

/// (v0.82, R112) Rescate por bandas de página: si la página tiene
/// bandas de cuerpo fuertes y la región reparte sus segmentos
/// entre ellas con flujo en al menos dos, el veredicto se mide
/// por banda (los racimos débiles interiores se unen a su banda).
/// Los rótulos pequeños de figura no cuentan para el veredicto
/// (letra menor que el 80% de la mediana de segmento), pero sí
/// salen dentro de su banda. None = no rescata; el camino de
/// racimos decide como antes.
fn columnas_por_bandas(
    region: &[Linea],
    bandas: &[(f32, f32)],
    config: &Config,
) -> Option<Vec<Vec<Linea>>> {
    if bandas.len() < 2 {
        return None;
    }
    let mut tamanos: Vec<f32> = Vec::new();
    for linea in region {
        for (_, frags) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
            tamanos.push(frags.iter().map(|f| f.tamano).fold(0.0f32, f32::max));
        }
    }
    if tamanos.is_empty() {
        return None;
    }
    tamanos.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mediana = tamanos[tamanos.len() / 2];
    let mut por_col: Vec<Vec<String>> = vec![Vec::new(); bandas.len()];
    let mut soporte = vec![0usize; bandas.len()];
    let mut total_seg = 0usize;
    let mut fuera = 0usize;
    for linea in region {
        let mut vistas = vec![false; bandas.len()];
        for (x_ini, frags) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
            let x_fin = frags.iter().map(|f| f.x + f.ancho).fold(0.0f32, f32::max);
            let k = banda_de_segmento(bandas, x_ini, x_fin);
            vistas[k] = true;
            total_seg += 1;
            let centro = (x_ini + x_fin) / 2.0;
            if centro < bandas[0].0 - 18.0 || centro > bandas[bandas.len() - 1].1 + 18.0 {
                fuera += 1;
            }
            let tam = frags.iter().map(|f| f.tamano).fold(0.0f32, f32::max);
            if tam >= 0.8 * mediana {
                let t: String = frags.iter().map(|f| f.texto.as_str()).collect();
                if !t.trim().is_empty() {
                    por_col[k].push(t);
                }
            }
        }
        for (k, v) in vistas.iter().enumerate() {
            if *v {
                soporte[k] += 1;
            }
        }
    }
    if std::env::var_os("NWISH_DEBUG_TABLA").is_some() {
        eprintln!("[tabla] bandas intento soporte={:?} fuera={}/{} mediana={:.1}", soporte, fuera, total_seg, mediana);
    }
    if total_seg == 0 || fuera * 10 > total_seg {
        return None;
    }
    let soporte_max = soporte.iter().copied().max().unwrap_or(0);
    let con_flujo: Vec<usize> = (0..bandas.len())
        .filter(|&k| soporte[k] >= 6 && soporte[k] * 5 >= 2 * soporte_max)
        .collect();
    if con_flujo.len() < 2 {
        return None;
    }
    if std::env::var_os("NWISH_DEBUG_TABLA").is_some() {
        eprintln!(
            "[tabla] bandas soporte={:?} fuera={}/{} veredicto={:?} primera={:?}",
            soporte,
            fuera,
            total_seg,
            veredicto_columnas(&por_col, &con_flujo, region.len()),
            region.first().map(|l| l.fragmentos.iter().map(|f| f.texto.as_str()).collect::<String>()).unwrap_or_default().chars().take(40).collect::<String>()
        );
    }
    veredicto_columnas(&por_col, &con_flujo, region.len()).ok()?;
    // Líneas por banda: cada segmento entero a su banda.
    let mut cols: Vec<Vec<Linea>> = vec![Vec::new(); bandas.len()];
    for linea in region {
        let mut por_banda: Vec<Vec<Fragmento>> = vec![Vec::new(); bandas.len()];
        for (x_ini, frags) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
            let x_fin = frags.iter().map(|f| f.x + f.ancho).fold(0.0f32, f32::max);
            let k = banda_de_segmento(bandas, x_ini, x_fin);
            por_banda[k].extend(frags);
        }
        for (k, mut frags) in por_banda.into_iter().enumerate() {
            if frags.is_empty() {
                continue;
            }
            frags.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
            let x = frags[0].x;
            let tamano = frags.iter().map(|f| f.tamano).fold(0.0f32, f32::max);
            cols[k].push(Linea {
                fragmentos: frags,
                x,
                y: linea.y,
                tamano,
                capitular: None,
            });
        }
    }
    let cols: Vec<Vec<Linea>> = cols.into_iter().filter(|c| !c.is_empty()).collect();
    if cols.len() < 2 {
        return None;
    }
    Some(cols)
}


/// (v0.82, R113) Partir una región mixta cuerpo+tabla/figura:
/// qué pasa — una tabla o diagrama ocupa una banda de columna y
/// el cuerpo fluye por la otra, entrelazados por y; la región
/// entera se juzga como tabla y el cuerpo queda tragado en
/// celdas (alto de más, orden roto). Por qué partir por banda es
/// general: con bandas de página fuertes, una banda es cuerpo si
/// sus segmentos de tamaño de cuerpo son anchos (≥55% de la
/// banda) y continúan la frase (ratio ≥0,5, ≥6 pares); si
/// exactamente una banda es cuerpo y la otra no (letra pequeña
/// de tabla/rótulo o sin continuación), la región se parte por
/// banda y cada parte sigue su camino (tabla a tabla, cuerpo a
/// párrafos). Si ambas son cuerpo no se parte: es texto a dos
/// columnas y lo rescata R112. (v0.82, medido y rechazado:
/// bajar el ratio a 0,4 con tamaño modal partía más regiones
/// pero el orden del pesado caía 68,2→67,0.) (v0.83, medido y
/// rechazado: la región apilada tabla-arriba/cuerpo-en-ambas-
/// bandas —ambas bandas cuerpo por el tramo inferior— partida
/// por banda cuando una concentra ≥6 filas multisegmento
/// mejoraba la dy mediana del pesado 165,6→157,3 pero bajaba
/// el orden 68,2→67,7 y presentes 91,2→91,1; con corte por
/// tramo vertical el orden caía a 66,9. Sin ganancia de
/// páginas en ninguna variante: revertido.)
pub(crate) fn partir_region_mixta(
    region: &[Linea],
    bandas: &[(f32, f32)],
    config: &Config,
) -> Option<Vec<Vec<Linea>>> {
    if bandas.len() != 2 || region.len() < 12 {
        return None;
    }
    let tam_max = region
        .iter()
        .flat_map(|l| l.fragmentos.iter().map(|f| f.tamano))
        .fold(0.0f32, f32::max);
    if tam_max <= 0.0 {
        return None;
    }
    // Segmentos por banda: (texto, ancho, tam) y líneas por banda.
    let mut textos: Vec<Vec<String>> = vec![Vec::new(), Vec::new()];
    let mut anchos: Vec<Vec<f32>> = vec![Vec::new(), Vec::new()];
    let mut partes: Vec<Vec<Linea>> = vec![Vec::new(), Vec::new()];
    for linea in region {
        let mut por_banda: Vec<Vec<Fragmento>> = vec![Vec::new(), Vec::new()];
        for (x_ini, frags) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
            let x_fin = frags.iter().map(|f| f.x + f.ancho).fold(0.0f32, f32::max);
            let k = banda_de_segmento(bandas, x_ini, x_fin);
            let tam = frags.iter().map(|f| f.tamano).fold(0.0f32, f32::max);
            if tam >= 0.85 * tam_max {
                let t: String = frags.iter().map(|f| f.texto.as_str()).collect();
                if !t.trim().is_empty() {
                    textos[k].push(t);
                    anchos[k].push(x_fin - x_ini);
                }
            }
            por_banda[k].extend(frags);
        }
        for (k, mut frags) in por_banda.into_iter().enumerate() {
            if frags.is_empty() {
                continue;
            }
            frags.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
            let x = frags[0].x;
            let tamano = frags.iter().map(|f| f.tamano).fold(0.0f32, f32::max);
            partes[k].push(Linea {
                fragmentos: frags,
                x,
                y: linea.y,
                tamano,
                capitular: None,
            });
        }
    }
    let es_cuerpo = |k: usize| -> bool {
        if textos[k].len() < 8 || partes[k].len() < 8 {
            return false;
        }
        let mut anchos_k = anchos[k].clone();
        anchos_k.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let ancho_med = anchos_k[anchos_k.len() / 2];
        if ancho_med < 0.55 * (bandas[k].1 - bandas[k].0) {
            return false;
        }
        // Continuación de frase (mismo criterio que el veredicto).
        let es_terminal = |t: &str| {
            t.trim_end()
                .chars()
                .last()
                .map(|c| matches!(c, '.' | '!' | '?' | ':' | ';' | '»' | '"' | '”'))
                .unwrap_or(true)
        };
        let mut pares = 0usize;
        let mut continua = 0usize;
        for w in textos[k].windows(2) {
            pares += 1;
            if !es_terminal(&w[0])
                && w[1]
                    .trim_start()
                    .chars()
                    .next()
                    .map(|c| c.is_lowercase())
                    .unwrap_or(false)
            {
                continua += 1;
            }
        }
        pares >= 6 && (continua as f32) >= 0.5 * (pares as f32)
    };
    let cuerpo = [es_cuerpo(0), es_cuerpo(1)];
    if std::env::var_os("NWISH_DEBUG_TABLA").is_some() {
        eprintln!("[tabla] mixta? cuerpo={:?} textos={:?} partes={:?} primera={:?}", cuerpo,
            textos.iter().map(|t| t.len()).collect::<Vec<_>>(),
            partes.iter().map(|p| p.len()).collect::<Vec<_>>(),
            region.first().map(|l| l.fragmentos.iter().map(|f| f.texto.as_str()).collect::<String>()).unwrap_or_default().chars().take(40).collect::<String>());
    }
    if cuerpo[0] == cuerpo[1] {
        return None;
    }
    if partes.iter().any(|p| p.len() < 6) {
        return None;
    }
    if std::env::var_os("NWISH_DEBUG_TABLA").is_some() {
        eprintln!(
            "[tabla] region mixta partida por banda: cuerpo={:?} lineas={:?}",
            cuerpo,
            partes.iter().map(|p| p.len()).collect::<Vec<_>>()
        );
    }
    Some(partes)
}


pub(crate) fn texto_en_columnas(
    region: &[Linea],
    usadas: &[f32],
    soporte: &[usize],
    bandas: &[(f32, f32)],
    config: &Config,
) -> Option<Vec<Vec<Linea>>> {
    let n = region.len();
    if n < 6 || usadas.len() < 2 {
        return rechazar_columnas(0);
    }
    // (v0.82, R112) Primero el rescate por bandas de página: une
    // los racimos débiles interiores a su banda fuerte. Si no
    // rescata, el camino de racimos decide como antes.
    if let Some(cols) = columnas_por_bandas(region, bandas, config) {
        return Some(cols);
    }
    // Fusión local (solo para este veredicto, sin tocar la geometría
    // de la tabla): un racimo débil pegado a otro fuerte es el mismo
    // comienzo de columna desplazado (líneas sangradas, encabezados
    // centrados). Sin ella, la columna se parte en dos y sus líneas
    // salen desordenadas.
    let (usadas, soporte) = fusionar_para_columnas(usadas, soporte);
    if usadas.len() < 2 {
        return rechazar_columnas(0);
    }
    // Columnas con flujo: con segmentos en al menos el 40% de las
    // líneas. Son las columnas de texto; las demás salen como
    // párrafos propios sin condicionar el veredicto.
    // (v0.45) El 40% se mide contra la columna con MÁS apoyo, no
    // contra todas las líneas de la región: con 3+ columnas de texto
    // (Cosmos p. 83: tres columnas de prosa) cada columna solo aparece
    // en ~1/3 de las líneas y ninguna llegaba al 40% absoluto, así que
    // la región se degradaba a párrafos con las columnas pegadas. Con
    // 2 columnas el umbral no cambia (la columna más larga cubre casi
    // todas las líneas).
    let soporte_max = soporte.iter().copied().max().unwrap_or(0);
    let con_flujo: Vec<usize> = (0..usadas.len())
        .filter(|&k| soporte[k] * 5 >= 2 * soporte_max)
        .collect();
    if con_flujo.is_empty() {
        return rechazar_columnas(1);
    }
    // Textos de cada columna, en orden de líneas.
    let mut por_col: Vec<Vec<String>> = vec![Vec::new(); usadas.len()];
    for linea in region {
        for (x_ini, frags) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
            let col = racimo_cercano(&usadas, x_ini);
            let t: String = frags.iter().map(|f| f.texto.as_str()).collect();
            if !t.trim().is_empty() {
                por_col[col].push(t);
            }
        }
    }
    // Veredicto compartido (pies, pares, ratios): ver
    // veredicto_columnas. (v0.51, W3: si TODAS las columnas con
    // flujo empiezan por pie de figura/tabla, no es texto corrido.)
    if let Err(i) = veredicto_columnas(&por_col, &con_flujo, n) {
        return rechazar_columnas(i);
    }
    // Líneas de cada columna (de izquierda a derecha), con sus
    // fragmentos repartidos por columna. Una columna sin líneas no
    // aporta nada.
    let mut cols: Vec<Vec<Linea>> = Vec::new();
    for k in 0..usadas.len() {
        let ls = lineas_de_columna(region, &usadas, k, config);
        if !ls.is_empty() {
            cols.push(ls);
        }
    }
    if cols.len() < 2 {
        return rechazar_columnas(0);
    }
    Some(cols)
}

/// ¿Todas las columnas de una región llevan texto fluido? (v0.39)
/// Una columna lleva flujo si tiene al menos el 40% de las líneas de
/// la columna más larga (el mismo 40% que `texto_en_columnas` usa
/// para el soporte). Sin esta guarda, una región de 2 columnas de
/// cuerpo + una columna extraña corta (p. ej. el pie de una figura
/// en la columna lateral, 2 líneas entre 25 del cuerpo, Cosmos p20)
/// se convertiría en sección a 3 columnas y el pie pasaría a ser la
/// tercera columna del cuerpo. Con la guarda, esas regiones quedan
/// como párrafos apilados, como antes de v0.39.
pub(crate) fn todas_columnas_con_flujo(cols: &[Vec<Linea>]) -> bool {
    let max = cols.iter().map(|c| c.len()).max().unwrap_or(0);
    if max == 0 {
        return false;
    }
    cols.iter().all(|c| c.len() * 5 >= max * 2)
}

/// ¿Empieza este texto como un pie de figura/tabla («Figura 3.1. ...»)?
/// Misma lista de prefijos que `es_pie_figura` / `numero_pie` en
/// reconstruccion_figuras.rs, a nivel de texto: el prefijo debe ir
/// seguido de un número (una referencia del tipo «Figura 3.1 muestra…»
/// al inicio de un párrafo de cuerpo no es un pie, pero un pie siempre
/// lleva su número).
pub(crate) fn es_inicio_pie(texto: &str) -> bool {
    let t = texto.trim_start().to_lowercase();
    for pref in [
        "figura ", "tabla ", "gráfico ", "grafico ", "figure ", "table ",
    ] {
        if let Some(resto) = t.strip_prefix(pref) {
            return resto
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false);
        }
    }
    false
}

/// ¿Es esta columna un pie de figura (o varios pies apilados en la
/// misma columna lateral)? Un pie largo (≥8 líneas, vano ≥80 pt)
/// llega al apoyo fuerte de `reapertura_tras_figura` y se haría pasar
/// por columna de cuerpo: abriría una columna de más (Cosmos p.22,
/// Fig 3.1: 13 líneas a 8,5 pt en x 419,1) o cerraría la sección sobre
/// el propio pie (Cosmos p.86/p.170: dos pies apilados en x 417,6/
/// 420,5, 12–13 líneas entre los dos). Un pie se reconoce por su
/// primera línea («Figura N. ...») y por ir en cuerpo pequeño
/// (≤9,5 pt; el cuerpo va a 10,3 pt): una columna que mezcla cuerpo
/// (10,3 pt) con un pie en su misma x no es un pie, es cuerpo con un
/// pie pegado, y no se excluye.
pub(crate) fn es_columna_pie(col: &[Linea]) -> bool {
    if col.is_empty() {
        return false;
    }
    let tam_max = col
        .iter()
        .flat_map(|l| l.fragmentos.iter().map(|f| f.tamano))
        .fold(0.0f32, f32::max);
    if tam_max > 9.5 {
        return false;
    }
    col.iter()
        .find(|l| {
            l.fragmentos
                .iter()
                .any(|f| !f.texto.trim().is_empty())
        })
        .map(|l| {
            let t: String = l
                .fragmentos
                .iter()
                .map(|f| f.texto.as_str())
                .collect();
            es_inicio_pie(&t)
        })
        .unwrap_or(false)
}

/// ¿Puede este párrafo pertenecer al tramo de reapertura (v0.42,
/// punto 3)? Solo cuerpo: un pie de figura (texto «Figura N. ...»
/// en cuerpo pequeño, aunque comparta columna con el cuerpo) no puede
/// abrir ni cerrar la sección, y un párrafo vacío (espaciador) no
/// puede anclar su cierre. Los demás bloques (no párrafos) no se
/// excluyen aquí: el tramo los ignora por su y como antes.
pub(crate) fn es_parrafo_tramo(b: &Bloque) -> bool {
    match b {
        Bloque::Parrafo { corridas, .. } => {
            let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
            if texto.trim().is_empty() {
                return false;
            }
            let tam_max = corridas
                .iter()
                .map(|c| c.tamano)
                .fold(0.0f32, f32::max);
            !(tam_max <= 9.5 && es_inicio_pie(&texto))
        }
        _ => true,
    }
}

/// Tramo de reapertura de columnas tras una figura (v0.42, punto 3):
/// cuando la sección completa se vetó por una columna corta (el pie
/// de una figura en columna lateral: `todas_columnas_con_flujo`
/// exige ≥40% de la columna más larga), el cuerpo puede seguir
/// siendo multicolumna bajo la figura. Devuelve (índices de las
/// columnas de cuerpo, hueco entre ellas, y inicial y final del
/// tramo donde se solapan). Una columna es de cuerpo si tiene apoyo
/// fuerte: ≥8 baselines y vano vertical ≥80 pt (los mismos umbrales
/// de `bandas_columna_cuerpo` en reconstruccion.rs: el folio y los
/// pies de figura no llegan); el solape debe tener ≥8 baselines de
/// cada columna fuerte y vano ≥80 pt dentro de él. Los pies y las
/// figuras no abren columnas: una columna débil nunca entra en la
/// sección. (v0.42, punto 3, corrección) Tampoco una columna de pie
/// aunque sea larga: `es_columna_pie` la aparta de las fuertes antes
/// de contar (un pie largo no es cuerpo). None = el cuerpo que sigue
/// no es multicolumna (p. ej. Cosmos p.201 tras las Fig 47.1/47.2:
/// solo la columna derecha) o el solape es demasiado corto para una
/// sección.
pub(crate) fn reapertura_tras_figura(
    cols: &[Vec<Linea>],
) -> Option<(Vec<usize>, f32, f32, f32)> {
    // Columnas fuertes (cuerpo), en orden de x (`cols` ya viene de
    // izquierda a derecha); cada columna viene en orden de y. Los
    // pies quedan fuera aunque tengan apoyo fuerte (ver
    // `es_columna_pie`).
    let fuertes: Vec<usize> = cols
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            !es_columna_pie(c)
                && c.len() >= 8
                && match (c.first(), c.last()) {
                    (Some(primera), Some(ultima)) => ultima.y - primera.y >= 80.0,
                    _ => false,
                }
        })
        .map(|(k, _)| k)
        .collect();
    if fuertes.len() < 2 {
        return None;
    }
    let y_ini = fuertes
        .iter()
        .map(|&k| cols[k].first().map(|l| l.y).unwrap_or(f32::INFINITY))
        .fold(f32::NEG_INFINITY, f32::max);
    let y_fin = fuertes
        .iter()
        .map(|&k| cols[k].last().map(|l| l.y).unwrap_or(f32::NEG_INFINITY))
        .fold(f32::INFINITY, f32::min);
    if y_fin - y_ini < 80.0 {
        return None;
    }
    // Cada columna fuerte debe tener ≥8 baselines dentro del solape
    // y vano ≥80 pt dentro de él.
    for &k in &fuertes {
        let dentro: Vec<&Linea> = cols[k]
            .iter()
            .filter(|l| l.y >= y_ini && l.y <= y_fin)
            .collect();
        if dentro.len() < 8 {
            return None;
        }
        let vano = dentro.last().map(|l| l.y).unwrap_or(0.0)
            - dentro.first().map(|l| l.y).unwrap_or(0.0);
        if vano < 80.0 {
            return None;
        }
    }
    // Hueco: el menor entre columnas fuertes consecutivas (w:cols
    // lleva un solo espacio para todas).
    let espacio = fuertes
        .windows(2)
        .map(|w| hueco_entre_columnas(&cols[w[0]], &cols[w[1]]))
        .fold(f32::INFINITY, f32::min);
    let espacio = if espacio.is_finite() { espacio } else { 18.0 };
    Some((fuertes, espacio, y_ini, y_fin))
}

/// Líneas de una columna de la región: los fragmentos de cada línea
/// que caen en ese racimo, en orden de y (v0.20). Un segmento va entero
/// a la columna de su inicio, igual que en la construcción de tablas.
pub(crate) fn lineas_de_columna(
    region: &[Linea],
    usadas: &[f32],
    col: usize,
    config: &Config,
) -> Vec<Linea> {
    // (v0.79, R100) Márgenes de columna por inicios de línea con
    // soporte; una línea que cabe entera en una columna es de esa
    // columna aunque la justificación abra huecos > hueco_segmento
    // entre palabras (sus segmentos tardíos caían por cercanía al
    // centroide contaminado de la otra columna).
    let margenes: Vec<f32> = {
        let inicios: Vec<f32> = region
            .iter()
            .map(|l| l.fragmentos.iter().map(|f| f.x).fold(f32::INFINITY, f32::min))
            .filter(|x| x.is_finite())
            .collect();
        let rac = racimos(inicios.clone(), 6.0);
        let con_soporte: Vec<f32> = rac
            .into_iter()
            .filter(|c| inicios.iter().filter(|x| (*x - *c).abs() <= 6.0).count() >= 3)
            .collect();
        if con_soporte.len() == usadas.len() { con_soporte } else { Vec::new() }
    };
    let mut out: Vec<Linea> = Vec::new();
    for linea in region {
        let mut frags: Vec<Fragmento> = Vec::new();
        let x0 = linea.fragmentos.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
        let x1 = linea.fragmentos.iter().map(|f| f.x + f.ancho).fold(0.0f32, f32::max);
        let entera = if margenes.is_empty() {
            None
        } else {
            (0..margenes.len()).find(|&k| {
                x0 >= margenes[k] - 6.0
                    && (k + 1 >= margenes.len() || x1 <= margenes[k + 1] - 12.0)
                    && (k == 0 || x0 >= margenes[k] - 6.0)
                    && (k + 1 >= margenes.len() || x0 < margenes[k + 1] - 12.0)
            })
        };
        if let Some(k) = entera {
            if k == col {
                frags = linea.fragmentos.clone();
            }
        } else {
            for (x_ini, fs) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
                if racimo_cercano(usadas, x_ini) == col {
                    frags.extend(fs);
                }
            }
        }
        if frags.is_empty() {
            continue;
        }
        frags.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
        let x = frags[0].x;
        let tamano = frags.iter().map(|f| f.tamano).fold(0.0f32, f32::max);
        out.push(Linea {
            fragmentos: frags,
            x,
            y: linea.y,
            tamano,
            capitular: None,
        });
    }
    out
}

/// Rango vertical (y0, y1) de una fila lógica a partir de SUS líneas
/// (±6 pt, igual que el camino sin bordes): el sombreado de la celda
/// se mide contra los rellenos que cubren esa fila, no contra toda
/// la banda que la contiene (ver el uso en `region_a_tabla`).
fn rango_de_fila(lineas: &[&Linea]) -> (f32, f32) {
    let y0 = lineas
        .iter()
        .map(|l| l.y)
        .fold(f32::INFINITY, f32::min)
        - 6.0;
    let y1 = lineas
        .iter()
        .map(|l| l.y + l.tamano)
        .fold(0.0f32, f32::max)
        + 6.0;
    (y0, y1)
}

/// (v0.45, R2) Una celda VACÍA hereda el sombreado de su fila cuando
/// el mismo relleno cubre ≥50% de la celda Y al menos dos celdas con
/// texto de esa misma fila llevan ese mismo relleno (banda de fila, no
/// fondo de figura vecina): sin esto, la columna vacía A del padrón
/// dejaba 740 huecos blancos en el encabezado gris (una celda vacía
/// por tabla). `candidatos` es el relleno candidato de cada celda de
/// la fila, en el mismo orden (lo devuelve `asignar` aunque la celda
/// no lleve texto).
fn heredar_sombreado_vacias(fila: &mut [Celda], candidatos: &[Option<String>]) {
    // Primero se cuentan, por relleno, las celdas con texto que ya lo
    // llevan; después se hereda (no se puede leer la fila mientras se
    // itera sobre ella en mutable).
    let mut heredar: Vec<Option<String>> = vec![None; fila.len()];
    for (i, celda) in fila.iter().enumerate() {
        if celda.tiene_texto() || celda.sombreado.is_some() {
            continue;
        }
        let Some(hex) = candidatos.get(i).and_then(|c| c.clone()) else {
            continue;
        };
        let con_texto = fila
            .iter()
            .filter(|c| c.tiene_texto() && c.sombreado.as_deref() == Some(hex.as_str()))
            .count();
        if con_texto >= 2 {
            heredar[i] = Some(hex);
        }
    }
    for (celda, hex) in fila.iter_mut().zip(heredar.into_iter()) {
        if let Some(hex) = hex {
            celda.sombreado = Some(hex);
        }
    }
}

/// Extensión vertical del texto de una celda (primera baseline −
/// tamaño … última baseline + descendentes), o None si no trae
/// texto. Es la medida que usa `asignar` para el sombreado.
fn extension_texto_celda(celda: &Celda) -> Option<(f32, f32)> {
    let mut ty0 = f32::INFINITY;
    let mut ty1 = f32::NEG_INFINITY;
    for (i, y) in celda.lineas_y.iter().enumerate() {
        let tam = celda
            .lineas
            .get(i)
            .map(|l| l.iter().map(|c| c.tamano).fold(0.0f32, f32::max))
            .unwrap_or(0.0);
        ty0 = ty0.min(*y - tam);
        ty1 = ty1.max(*y + 0.25 * tam);
    }
    if ty0.is_finite() && ty1 > ty0 {
        Some((ty0, ty1))
    } else {
        None
    }
}

/// Extensión vertical del texto de una fila (unión de sus celdas
/// con texto), o None si ninguna trae texto. Una celda vacía se
/// mide contra ella (ver `asignar`): el relleno de la fila cubre
/// la extensión del texto, no el rango acolchado de la banda.
fn extension_texto_fila(fila: &[Celda]) -> Option<(f32, f32)> {
    let mut out: Option<(f32, f32)> = None;
    for celda in fila {
        if let Some((a, b)) = extension_texto_celda(celda) {
            out = Some(match out {
                None => (a, b),
                Some((x, y)) => (x.min(a), y.max(b)),
            });
        }
    }
    out
}

/// Depuración temporal (solo con NWISH_DEBUG_TABLA=1): registra el
/// veredicto de cada región con su primera y última línea, para
/// localizar qué regla degrada una región a párrafos.
fn depurar_region(motivo: &str, region: &[Linea]) {
    if std::env::var_os("NWISH_DEBUG_TABLA").is_none() {
        return;
    }
    let texto = |l: &Linea| {
        l.fragmentos
            .iter()
            .map(|f| f.texto.as_str())
            .collect::<Vec<_>>()
            .join("")
    };
    let primera = region
        .first()
        .map(&texto)
        .unwrap_or_default()
        .chars()
        .take(60)
        .collect::<String>();
    let ultima = region
        .last()
        .map(&texto)
        .unwrap_or_default()
        .chars()
        .take(60)
        .collect::<String>();
    eprintln!(
        "[tabla] {} lineas={} primera={:?} ultima={:?}",
        motivo,
        region.len(),
        primera,
        ultima
    );
}

/// (v0.97, R152) Columnas usadas por la región: racimos de inicios de
/// segmento y sus fusiones (débiles, borde derecho, solape, encabezado
/// contenido). Extraído verbatim de `region_a_tabla` sin cambio de
/// comportamiento; None = menos de dos columnas, región rechazada.
fn columnas_usadas_region(
    region: &[Linea],
    config: &Config,
) -> Option<(Vec<f32>, Vec<usize>, Vec<f32>, Vec<f32>)> {
// Columnas usadas por la región: inicios de segmento de TODAS sus líneas
// (no solo inicios de línea: la tercera columna de una tabla casi nunca
// inicia una línea). Se agrupan con tolerancia amplia porque una misma
// columna puede tener el texto ligeramente desplazado (p. ej. "#" a 77.8
// y los números a 81.8).
let mut inicios_segmento: Vec<f32> = Vec::new();
for linea in region {
    for (x, _) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
        inicios_segmento.push(x);
    }
}
let mut usadas = racimos(inicios_segmento, 6.0);
if usadas.len() < 2 {
    depurar_region("ninguna:usadas-menor-2", region);
    return None;
}
// Fusiona racimos débiles en uno fuerte cercano: las palabras del
// encabezado, centradas, empiezan desplazadas respecto a los datos
// y crean columnas fantasma (p. ej. "LENGUAJE" a 297 frente a los
// datos a 318.5). Un racimo con poco soporte (aparece en 1-2 líneas)
// que está a menos de 28 pt de otro con 3× su soporte es el mismo
// comienzo de columna desplazado, no una columna real.
let mut soporte = vec![0usize; usadas.len()];
for linea in region {
    let mut vistos = vec![false; usadas.len()];
    for (x, _) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
        if let Some(k) = usadas.iter().position(|c| (x - *c).abs() <= 6.0) {
            vistos[k] = true;
        }
    }
    for (k, v) in vistos.iter().enumerate() {
        if *v {
            soporte[k] += 1;
        }
    }
}
fusionar_debiles(&mut usadas, &mut soporte);
// Fusiona racimos por borde derecho compartido (v0.11): una
// columna de números alineados a la derecha tiene inicios
// distintos (150, 5, 1000) pero el mismo borde derecho. Dos
// columnas distintas casi nunca comparten el borde derecho dentro
// de 6 pt: es la misma columna, no dos. Se usa la mediana de los
// bordes derechos de los segmentos que empiezan en cada racimo.
loop {
    let mut derechos: Vec<Vec<f32>> = vec![Vec::new(); usadas.len()];
    for linea in region {
        for (x_ini, frags) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
            let k = racimo_cercano(&usadas, x_ini);
            let fin = frags
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max);
            derechos[k].push(fin);
        }
    }
    let mut medianas: Vec<Option<f32>> = Vec::with_capacity(usadas.len());
    for mut v in derechos {
        if v.is_empty() {
            medianas.push(None);
        } else {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            medianas.push(Some(v[v.len() / 2]));
        }
    }
    // Par con bordes derechos más cercanos cuyos inicios estén
    // cerca (una columna de números no mide más de ~60 pt).
    let mut mejor: Option<(usize, usize)> = None;
    let mut mejor_d = f32::INFINITY;
    for i in 0..usadas.len() {
        let Some(mi) = medianas[i] else { continue };
        for j in i + 1..usadas.len() {
            let Some(mj) = medianas[j] else { continue };
            let d = (mi - mj).abs();
            let di = (usadas[i] - usadas[j]).abs();
            if d <= 6.0 && di <= 60.0 && d < mejor_d {
                mejor = Some((i, j));
                mejor_d = d;
            }
        }
    }
    match mejor {
        None => break,
        Some((i, j)) => {
            let si = soporte[i] as f32;
            let sj = soporte[j] as f32;
            usadas[j] = (usadas[j] * sj + usadas[i] * si) / (sj + si);
            soporte[j] += soporte[i];
            usadas.remove(i);
            soporte.remove(i);
        }
    }
}
// El encabezado centrado de la columna fusionada puede quedar como
// racimo débil: una segunda pasada lo une a su columna fuerte.
fusionar_debiles(&mut usadas, &mut soporte);
// Fusiona racimos débiles por solape de intervalo (v0.11): el
// encabezado de una columna, centrado o alineado a la izquierda,
// empieza desplazado respecto a los datos (p. ej. "Importe" a 200
// frente a los números a 220-244) pero su intervalo [inicio, fin]
// solapa el de su columna. Dos columnas distintas no se solapan:
// sus textos están separados por un hueco. Se elige la columna
// con mayor solape.
let mut inicios: Vec<f32> = vec![f32::MAX; usadas.len()];
let mut fines: Vec<f32> = vec![0.0; usadas.len()];
for linea in region {
    for (x_ini, frags) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
        let k = racimo_cercano(&usadas, x_ini);
        inicios[k] = inicios[k].min(x_ini);
        let fin = frags
            .iter()
            .map(|f| f.x + f.ancho)
            .fold(0.0f32, f32::max);
        fines[k] = fines[k].max(fin);
    }
}
// (v0.45, R2a) Encabezado centrado contenido: un racimo DÉBIL
// (soporte ≤2 líneas) cuyo intervalo completo [inicio, fin] está
// CONTENIDO en el intervalo de una columna fuerte es el encabezado
// de esa columna, no una columna nueva: se fusiona con ella sin
// importar la distancia. El «NOMBRE» centrado del padrón, [396,
// 465], vive dentro de la columna de nombres [211, 493], a 185 pt
// de su inicio: ni la fusión por cercanía (28 pt) ni la de solape
// (60 pt) lo alcanzan, y la columna se partía en dos. Si varias
// columnas fuertes lo contienen, se elige la de intervalo más
// estrecho (la más específica); a igualdad, la más cercana en x.
// Basta el contenido CASI total (≥75% de su ancho) con el centro
// dentro: el encabezado centrado puede sobresalir unos puntos del
// intervalo de los datos de su página (en la última del padrón
// «NOMBRE» termina 6,2 pt más allá del nombre más largo de la
// página) sin dejar de ser el encabezado de esa columna. (v0.46,
// R2: el 80% dejaba fuera el único fantasma que quedó, p. 174 del
// padrón: el nombre más largo termina en 450,2 y el solape del
// encabezado es 78,5%; el centro dentro y el guarda 3× siguen
// discriminando contra columnas vecinas.)
loop {
    let mut fusion: Option<(usize, usize)> = None;
    for i in 0..usadas.len() {
        if soporte[i] > 2 {
            continue;
        }
        let mut mejor: Option<(usize, f32, f32)> = None;
        for j in 0..usadas.len() {
            if i == j || soporte[j] < 3 * soporte[i].max(1) {
                continue;
            }
            let ancho_i = fines[i] - inicios[i];
            let solape_ij = fines[i].min(fines[j]) - inicios[i].max(inicios[j]);
            let centro_i = (inicios[i] + fines[i]) / 2.0;
            if solape_ij >= 0.75 * ancho_i.max(1.0)
                && centro_i >= inicios[j]
                && centro_i <= fines[j]
            {
                let ancho = fines[j] - inicios[j];
                let dist = (usadas[i] - usadas[j]).abs();
                let es_mejor = match mejor {
                    None => true,
                    Some((_, am, dm)) => {
                        ancho < am - 1.0 || ((ancho - am).abs() <= 1.0 && dist < dm)
                    }
                };
                if es_mejor {
                    mejor = Some((j, ancho, dist));
                }
            }
        }
        if let Some((j, _, _)) = mejor {
            fusion = Some((i, j));
            break;
        }
    }
    match fusion {
        None => break,
        Some((i, j)) => {
            let si = soporte[i] as f32;
            let sj = soporte[j] as f32;
            usadas[j] = (usadas[j] * sj + usadas[i] * si) / (sj + si);
            soporte[j] += soporte[i];
            inicios[j] = inicios[j].min(inicios[i]);
            fines[j] = fines[j].max(fines[i]);
            usadas.remove(i);
            soporte.remove(i);
            inicios.remove(i);
            fines.remove(i);
        }
    }
}
loop {
    let mut fusion: Option<(usize, usize)> = None;
    for i in 0..usadas.len() {
        // (v0.45) Un racimo FUERTE también se fusiona por solape,
        // pero solo por solape casi total (≥80% de su ancho) y con
        // centros cercanos: los valores del expediente del padrón
        // se parten en dos racimos fuertes por su distinta longitud
        // («86 T.E.» frente a «90 C») y la columna se partía en
        // dos. Un solape parcial entre columnas distintas no basta.
        let ancho_i = fines[i] - inicios[i];
        let fuerte = soporte[i] > 2;
        let centro_i = (inicios[i] + fines[i]) / 2.0;
        let mut mejor: Option<(usize, f32)> = None;
        for j in 0..usadas.len() {
            if i == j {
                continue;
            }
            // (v0.46, R1) Dos racimos FUERTES son la misma columna
            // centrada con valores de distinta longitud cuando sus
            // intervalos se solapan ≥80% del más estrecho y sus
            // centros coinciden (≤6 pt): el expediente del padrón
            // se partía en «58»/«58.1» (soportes 17/19, centros
            // 711,55) y el guarda 3× lo bloqueaba; en p. 727 los
            // soportes son 7/23 (ratio 3,29) y el guarda lo sigue
            // bloqueando, así que la proporción NO discrimina: lo
            // que identifica la columna es la coincidencia de
            // centros con solape casi total. El umbral de borde
            // derecho en función de la fuente no lo arregla (las
            // diferencias llegan a 21,3 pt, más de 2 dígitos). La
            // coincidencia de centros distingue este caso de una
            // columna estrecha anidada en el intervalo de una
            // ancha, cuyos centros difieren.
            let comparable = fuerte && soporte[j] > 2;
            if !comparable && soporte[j] < 3 * soporte[i].max(1) {
                continue;
            }
            let solape = fines[i].min(fines[j]) - inicios[i].max(inicios[j]);
            let di = (usadas[i] - usadas[j]).abs();
            let ancho_j = fines[j] - inicios[j];
            let vale = if comparable {
                let centro_j = (inicios[j] + fines[j]) / 2.0;
                solape >= 0.8 * ancho_i.min(ancho_j).max(1.0)
                    && (centro_i - centro_j).abs() <= 6.0
                    && di <= 60.0
            } else if fuerte {
                solape >= 0.8 * ancho_i.max(1.0) && di <= 60.0
            } else {
                solape >= 8.0 && di <= 60.0
            };
            if vale && mejor.map(|(_, m)| solape > m).unwrap_or(true) {
                mejor = Some((j, solape));
            }
        }
        if let Some((j, _)) = mejor {
            fusion = Some((i, j));
            break;
        }
    }
    match fusion {
        None => break,
        Some((i, j)) => {
            let si = soporte[i] as f32;
            let sj = soporte[j] as f32;
            usadas[j] = (usadas[j] * sj + usadas[i] * si) / (sj + si);
            soporte[j] += soporte[i];
            inicios[j] = inicios[j].min(inicios[i]);
            fines[j] = fines[j].max(fines[i]);
            usadas.remove(i);
            soporte.remove(i);
            inicios.remove(i);
            fines.remove(i);
        }
    }
}
fusionar_debiles(&mut usadas, &mut soporte);
// (v0.47, WD) Tras las fusiones, los intervalos por columna se
// recalculan y los racimos se ordenan de izquierda a derecha:
// fusionar_debiles no actualiza inicios/fines (quedan
// desalineados con los racimos) y el promedio ponderado puede
// dejar los racimos desordenados, y todo lo que sigue (límites
// entre columnas, columna de un segmento) supone racimos
// ordenados. Sin esto, en unas páginas la columna de periodo
// salía antes que la de campos y en otras al revés.
{
    let mut inicios2: Vec<f32> = vec![f32::MAX; usadas.len()];
    let mut fines2: Vec<f32> = vec![0.0; usadas.len()];
    for linea in region {
        for (x_ini, frags) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
            let k = racimo_cercano(&usadas, x_ini);
            inicios2[k] = inicios2[k].min(x_ini);
            let fin = frags
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max);
            fines2[k] = fines2[k].max(fin);
        }
    }
    inicios = inicios2;
    fines = fines2;
    let mut orden: Vec<usize> = (0..usadas.len()).collect();
    orden.sort_by(|a, b| {
        usadas[*a]
            .partial_cmp(&usadas[*b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    usadas = orden.iter().map(|k| usadas[*k]).collect();
    soporte = orden.iter().map(|k| soporte[*k]).collect();
    inicios = orden.iter().map(|k| inicios[*k]).collect();
    fines = orden.iter().map(|k| fines[*k]).collect();
}
if usadas.len() < 2 {
    depurar_region("ninguna:usadas-menor-2-tras-fusion", region);
    return None;
}
    Some((usadas, soporte, inicios, fines))
}

/// (v0.97, R152) Borde exterior de la tabla por encadenamiento de
/// reglas verticales (antes clausura dentro de `region_a_tabla`;
/// cuerpo verbatim, parámetros explícitos).
fn cadena_exterior_tabla(
    reglas_v: &[crate::pdf_entrada::ReglaVertical],
    y_primera: f32,
    y_ultima: f32,
    desde: f32,
    hacia_izquierda: bool,
) -> Option<f32> {
    let mut actual_x = desde;
    let mut prev_vano: Option<(f32, f32)> = None;
    let mut encontrada: Option<f32> = None;
    loop {
        let mut mejor: Option<(f32, f32, f32)> = None;
        for r in reglas_v {
            if !(r.y0 >= y_primera - 40.0 && r.y1 <= y_ultima + 40.0) {
                continue;
            }
            let paso = if hacia_izquierda {
                actual_x - r.x
            } else {
                r.x - actual_x
            };
            if paso <= 0.0 || paso > 80.0 {
                continue;
            }
            if let Some((py0, py1)) = prev_vano {
                let sol = (r.y1.min(py1) - r.y0.max(py0)).max(0.0);
                let corto = (r.y1 - r.y0).min(py1 - py0).max(1.0);
                if sol < 0.5 * corto {
                    continue;
                }
            }
            let es_mejor = match mejor {
                None => true,
                Some((m, _, _)) => {
                    if hacia_izquierda {
                        r.x > m
                    } else {
                        r.x < m
                    }
                }
            };
            if es_mejor {
                mejor = Some((r.x, r.y0, r.y1));
            }
        }
        match mejor {
            None => break,
            Some((x, y0, y1)) => {
                encontrada = Some(x);
                actual_x = x;
                prev_vano = Some((y0, y1));
            }
        }
    }
    encontrada
}

/// (v0.97, R152) Resultado de medir la rejilla dibujada de una región:
/// columnas ya fusionadas con la rejilla, bordes verticales únicos y
/// columnas exteriores vacías detectadas.
struct RejillaRegion {
    usadas: Vec<f32>,
    soporte: Vec<usize>,
    inicios: Vec<f32>,
    fines: Vec<f32>,
    xs_borde_unicos: Vec<f32>,
    bordes_rejilla: Option<Vec<f32>>,
    vacia_izq: bool,
    vacia_der: bool,
    x0_tabla: f32,
    x1_tabla: f32,
    y_primera: f32,
    y_ultima: f32,
}

/// (v0.97, R152) Bordes verticales dibujados, fusión por celda de la
/// rejilla, columnas desde la rejilla (R143) y columna exterior vacía
/// (R2b). Extraído verbatim de `region_a_tabla`.
#[allow(clippy::too_many_arguments)]
fn rejilla_dibujada_region(
    region: &[Linea],
    reglas: &[crate::pdf_entrada::ReglaHorizontal],
    reglas_v: &[crate::pdf_entrada::ReglaVertical],
    config: &Config,
    mut usadas: Vec<f32>,
    mut soporte: Vec<usize>,
    mut inicios: Vec<f32>,
    mut fines: Vec<f32>,
) -> RejillaRegion {
// Filas por los bordes dibujados (reglas horizontales) si los hay:
// cada banda entre dos bordes es una fila. Sin bordes, por hueco
// vertical (v0.1).
let x0_tabla = usadas[0];
let x1_tabla = region
    .iter()
    .flat_map(|l| l.fragmentos.iter().map(|f| f.x + f.ancho))
    .fold(0.0f32, f32::max);
let y_primera = region.first().map(|l| l.y).unwrap_or(0.0);
let y_ultima = region.last().map(|l| l.y).unwrap_or(0.0);
// Posiciones x de los bordes verticales dibujados en la tabla
// (se calculan aquí, antes de partir las filas, porque R2b los
// necesita para detectar la columna exterior vacía). El margen es
// amplio (±80 pt): el borde exterior de la tabla queda fuera del
// texto (la celda tiene respiro y el texto puede ir centrado), y
// la selección por cercanía elige el borde real y no la línea de
// fondo de la página.
// Cada borde puede venir dibujado varias veces con pequeños
// desplazamientos: Word dibuja el borde de la celda y el de la
// tabla (0.5 pt), y el rectángulo de relleno del encabezado aporta
// sus bordes (5-6 pt dentro de la celda). Esas líneas extra no son
// bordes de columna: se agrupan las x cercanas (cadena de huecos
// <= 6 pt) y de cada racimo se queda la x con mayor cobertura
// vertical dentro de la tabla — el borde real se dibuja en cada
// fila, mientras que el del relleno solo cubre el encabezado.
let mut xs_borde: Vec<(f32, f32, f32)> = Vec::new();
for r in reglas_v {
    if r.x >= x0_tabla - 80.0
        && r.x <= x1_tabla + 80.0
        && r.y1 >= y_primera - 5.0
        && r.y0 <= y_ultima + 5.0
    {
        xs_borde.push((r.x, r.y0, r.y1));
    }
}
xs_borde.sort_by(|a, b| {
    a.0.partial_cmp(&b.0)
        .unwrap_or(std::cmp::Ordering::Equal)
});
let mut xs_borde_unicos: Vec<f32> = Vec::new();
let mut i = 0;
while i < xs_borde.len() {
    let mut j = i + 1;
    while j < xs_borde.len() && (xs_borde[j].0 - xs_borde[j - 1].0).abs() <= 6.0 {
        j += 1;
    }
    // Representante del racimo: la x con mayor cobertura total
    // (las líneas duplicadas a 0.5 pt se suman).
    let mut mejor_x = xs_borde[i].0;
    let mut mejor_cob = -1.0f32;
    for k in i..j {
        let mut cob = 0.0f32;
        for m in i..j {
            if (xs_borde[m].0 - xs_borde[k].0).abs() <= 0.6 {
                cob += (xs_borde[m].2 - xs_borde[m].1).max(0.0);
            }
        }
        if cob > mejor_cob {
            mejor_cob = cob;
            mejor_x = xs_borde[k].0;
        }
    }
    xs_borde_unicos.push(mejor_x);
    i = j;
}
// (v0.47, WD) Fusión por celda de la rejilla dibujada: dos
// racimos de inicios que caen dentro de la misma celda de la
// rejilla vertical dibujada son la misma columna, no dos: el
// encabezado centrado de una columna estrecha y sus valores
// centrados empiezan desplazados (la boleta: «PERIODO DE
// EVALUACIÓN» a 23,8 y los marcadores «1er/2do/3er» a 30,2
// caen en la misma celda de 22 pt, y el punto medio entre
// ambos partía la columna siguiente). Solo dentro de la
// rejilla dibujada (al menos 3 verticales que cubren la mitad
// de la altura de la región, y ambos racimos entre la primera
// y la última): sin reglas, dos columnas vecinas no tienen
// nada que las separe y la fusión las uniría todas. Y solo si
// los intervalos de texto de ambos racimos SE SOLAPAN y sus
// centros están CERCA (a 15 pt como mucho): el encabezado
// centrado y sus valores se desplazan pocos puntos dentro de
// una columna estrecha, mientras que dos columnas distintas
// empiezan al menos a una columna de distancia (la estelar:
// dos columnas a 124 pt, con intervalos solapados por un
// segmento largo que invade la vecina, se fusionaban). Sin el
// límite de distancia, la fusión unía columnas vecinas sin
// regla entre sus centros (Cosmos: la tabla estelar perdía
// una columna, «Plutón» y «Quaoar» se volvían una sola
// celda).
{
    let alto_region = (y_ultima - y_primera).max(1.0);
    let mut reglas_rejilla: Vec<f32> = Vec::new();
    for x in &xs_borde_unicos {
        let cob = reglas_v
            .iter()
            .filter(|r| (r.x - *x).abs() <= 6.0)
            .map(|r| (r.y1 - r.y0).max(0.0))
            .fold(0.0f32, f32::max);
        if cob >= 0.5 * alto_region {
            reglas_rejilla.push(*x);
        }
    }
    if reglas_rejilla.len() >= 3 {
        let x_ini_rejilla = reglas_rejilla[0];
        let x_fin_rejilla = *reglas_rejilla.last().unwrap();
        loop {
            let mut fusion: Option<(usize, usize)> = None;
            for k in 0..usadas.len().saturating_sub(1) {
                if usadas[k] < x_ini_rejilla - 3.0
                    || usadas[k + 1] > x_fin_rejilla + 3.0
                {
                    continue;
                }
                let separa = reglas_rejilla.iter().any(|x| {
                    *x > usadas[k] + 3.0 && *x < usadas[k + 1] - 3.0
                });
                let solapa = inicios[k + 1] < fines[k];
                let cerca = usadas[k + 1] - usadas[k] <= 15.0;
                if !separa && solapa && cerca {
                    fusion = Some((k, k + 1));
                    break;
                }
            }
            match fusion {
                None => break,
                Some((a, b)) => {
                    let sa = soporte[a] as f32;
                    let sb = soporte[b] as f32;
                    usadas[b] =
                        (usadas[b] * sb + usadas[a] * sa) / (sa + sb).max(1.0);
                    soporte[b] += soporte[a];
                    inicios[b] = inicios[b].min(inicios[a]);
                    fines[b] = fines[b].max(fines[a]);
                    usadas.remove(a);
                    soporte.remove(a);
                    inicios.remove(a);
                    fines.remove(a);
                }
            }
        }
    }
}
// (v0.92, R143) Columnas desde la rejilla dibujada: qué pasa —
// el encabezado centrado en su celda combinada empieza desplazado
// de los datos y crea una columna fantasma (la tabla salía con
// una columna de más, el encabezado en la fantasma con span y
// los datos corridos); por qué — las columnas se inferían solo
// de los inicios de texto, ignorando las verticales dibujadas.
// Si la rejilla vertical dibujada es clara (al menos 3 bordes
// con cobertura de la mitad de la región, separados >=12 pt,
// abarcando el texto, con al menos 2 niveles horizontales que
// cubren el 40% del ancho, y sin inventar columnas: como mucho
// una más que los racimos de texto, la exterior vacía), las
// columnas SON las celdas de la rejilla: los racimos que caen
// en la misma celda se fusionan (el encabezado centrado y sus
// datos) y los límites entre columnas son los bordes dibujados,
// no los puntos medios entre inicios. Guarda contra colapsar
// dos columnas reales cuya vertical casi no se dibuja (celdas
// combinadas en casi todas las filas): en cada celda de la
// rejilla puede haber como mucho un racimo fuerte (soporte
// >=3 líneas); los demás han de ser débiles (el encabezado).
let mut bordes_rejilla: Option<Vec<f32>> = None;
{
    let alto_region = (y_ultima - y_primera).max(1.0);
    let cobertura_v = |bx: f32| -> f32 {
        let mut segs: Vec<(f32, f32)> = reglas_v
            .iter()
            .filter(|r| (r.x - bx).abs() <= 3.0)
            .map(|r| (r.y0.max(y_primera), r.y1.min(y_ultima)))
            .filter(|(a, b)| b > a)
            .collect();
        segs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let (mut cubierto, mut cur0, mut cur1) = (0.0f32, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for (a, b) in segs {
            if a <= cur1 {
                cur1 = cur1.max(b);
            } else {
                if cur1 > cur0 {
                    cubierto += cur1 - cur0;
                }
                cur0 = a;
                cur1 = b;
            }
        }
        if cur1 > cur0 {
            cubierto += cur1 - cur0;
        }
        cubierto / alto_region
    };
    // Candidatas: las verticales dentro del tramo de las reglas
    // horizontales de la tabla (el borde exterior puede quedar
    // a más de 80 pt del último texto si la última columna es
    // ancha y su texto corto: xs_borde_unicos no lo veía y la
    // rejilla se descartaba entera).
    let (mut hx0, mut hx1) = (f32::INFINITY, 0.0f32);
    for r in reglas {
        if r.y >= y_primera - 40.0
            && r.y <= y_ultima + 40.0
            && r.x1 - r.x0 >= 40.0
            && r.x0 <= x1_tabla
            && r.x1 >= x0_tabla
        {
            hx0 = hx0.min(r.x0);
            hx1 = hx1.max(r.x1);
        }
    }
    let mut xs_cand: Vec<f32> = if hx0.is_finite() {
        reglas_v
            .iter()
            .filter(|r| {
                r.x >= hx0 - 6.0
                    && r.x <= hx1 + 6.0
                    && r.y1 >= y_primera - 5.0
                    && r.y0 <= y_ultima + 5.0
            })
            .map(|r| r.x)
            .collect()
    } else {
        xs_borde_unicos.clone()
    };
    xs_cand.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    // Racimos de x cercanas (<=6 pt: borde duplicado de celda y
    // de tabla, arista del relleno), representante el de mayor
    // cobertura, como en xs_borde_unicos.
    let mut cand: Vec<f32> = Vec::new();
    let mut i = 0;
    while i < xs_cand.len() {
        let mut j = i + 1;
        while j < xs_cand.len() && xs_cand[j] - xs_cand[j - 1] <= 6.0 {
            j += 1;
        }
        let mejor = xs_cand[i..j]
            .iter()
            .copied()
            .max_by(|a, b| {
                cobertura_v(*a)
                    .partial_cmp(&cobertura_v(*b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap();
        if cobertura_v(mejor) >= 0.5 {
            cand.push(mejor);
        }
        i = j;
    }
    let min_texto = region
        .iter()
        .flat_map(|l| segmentos_de_linea(l, config.hueco_segmento_min_pt))
        .map(|(x, _)| x)
        .fold(f32::INFINITY, f32::min);
    // Niveles horizontales que cubren el 40% del ancho de la
    // rejilla candidata: una rejilla de tabla los tiene; unas
    // verticales sueltas de una figura, no necesariamente.
    let niveles_h = if cand.len() >= 2 {
        let (gx0, gx1) = (cand[0], *cand.last().unwrap());
        let mut por_nivel: Vec<(f32, Vec<(f32, f32)>)> = Vec::new();
        for r in reglas {
            if r.y < y_primera - 40.0 || r.y > y_ultima + 40.0 {
                continue;
            }
            match por_nivel.iter_mut().find(|(y, _)| (r.y - *y).abs() <= 1.0) {
                Some((_, segs)) => segs.push((r.x0, r.x1)),
                None => por_nivel.push((r.y, vec![(r.x0, r.x1)])),
            }
        }
        por_nivel
            .iter()
            .filter(|(_, segs)| {
                let mut segs: Vec<(f32, f32)> = segs
                    .iter()
                    .map(|(a, b)| (a.max(gx0), b.min(gx1)))
                    .filter(|(a, b)| b > a)
                    .collect();
                segs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                let (mut cubierto, mut cur0, mut cur1) =
                    (0.0f32, f32::NEG_INFINITY, f32::NEG_INFINITY);
                for (a, b) in segs {
                    if a <= cur1 {
                        cur1 = cur1.max(b);
                    } else {
                        if cur1 > cur0 {
                            cubierto += cur1 - cur0;
                        }
                        cur0 = a;
                        cur1 = b;
                    }
                }
                if cur1 > cur0 {
                    cubierto += cur1 - cur0;
                }
                cubierto >= 0.4 * (gx1 - gx0).max(1.0)
            })
            .count()
    } else {
        0
    };
    let ncols_rejilla = cand.len().saturating_sub(1);
    let mut vale = cand.len() >= 3
        && ncols_rejilla >= 2
        && ncols_rejilla <= usadas.len() + 1
        && niveles_h >= 2
        && cand[0] <= min_texto + 3.0
        && *cand.last().unwrap() >= x1_tabla - 3.0
        && cand.windows(2).all(|w| w[1] - w[0] >= 12.0)
        && usadas
            .iter()
            .all(|u| *u >= cand[0] - 3.0 && *u <= *cand.last().unwrap() + 3.0);
    if vale {
        // Un solo racimo fuerte por celda de la rejilla y al
        // menos dos celdas con racimo (ver guarda arriba).
        let mut fuertes = vec![0usize; ncols_rejilla];
        let mut con_racimo = vec![false; ncols_rejilla];
        for (k, u) in usadas.iter().enumerate() {
            let col = cand[1..].iter().filter(|bx| *u >= **bx).count();
            let col = col.min(ncols_rejilla - 1);
            con_racimo[col] = true;
            if soporte[k] >= 3 {
                fuertes[col] += 1;
            }
        }
        vale = fuertes.iter().all(|n| *n <= 1)
            && con_racimo.iter().filter(|c| **c).count() >= 2;
        if vale {
            let mut nuevas_usadas = vec![0.0f32; ncols_rejilla];
            let mut nuevo_soporte = vec![0usize; ncols_rejilla];
            let mut nuevos_inicios = vec![f32::MAX; ncols_rejilla];
            let mut nuevos_fines = vec![0.0f32; ncols_rejilla];
            for (k, u) in usadas.iter().enumerate() {
                let col = cand[1..].iter().filter(|bx| *u >= **bx).count();
                let col = col.min(ncols_rejilla - 1);
                nuevas_usadas[col] += *u * soporte[k].max(1) as f32;
                nuevo_soporte[col] += soporte[k];
                nuevos_inicios[col] = nuevos_inicios[col].min(inicios[k]);
                nuevos_fines[col] = nuevos_fines[col].max(fines[k]);
            }
            for col in 0..ncols_rejilla {
                if nuevo_soporte[col] > 0 {
                    nuevas_usadas[col] /= nuevo_soporte[col] as f32;
                } else {
                    // Columna de la rejilla sin texto (la exterior
                    // vacía de R2b, ya dentro de la rejilla).
                    nuevas_usadas[col] = cand[col] + 6.0;
                    nuevos_inicios[col] = cand[col] + 6.0;
                    nuevos_fines[col] = cand[col + 1] - 6.0;
                }
            }
            usadas = nuevas_usadas;
            soporte = nuevo_soporte;
            inicios = nuevos_inicios;
            fines = nuevos_fines;
            bordes_rejilla = Some(cand);
        }
    }
}
// (v0.45, R2b) Borde exterior por encadenamiento y columna
// exterior vacía. El borde exterior de la tabla es la regla
// vertical dibujada MÁS EXTERIOR dentro del rango de la tabla, no
// la más cercana al primer racimo: desde el primer texto se avanza
// hacia fuera en pasos de como mucho 80 pt (la misma cercanía que
// usa el resto de bordes), solo por reglas contenidas en la altura
// de la tabla (una línea de fondo de página, que la cruza entera,
// no cuenta) y que solapan en vertical con la regla anterior (una
// regla de otra tabla vecina, con otro vano, corta la cadena). En
// el padrón la regla en 36,6 queda a 104 pt del primer texto y se
// alcanza en dos pasos (141 → 84,6 → 36,6) en vez de quedarse fuera
// por el tope de 80 pt. Si entre ese borde exterior y el primer
// texto hay una regla interior que comparte el vano vertical de
// las demás reglas de la tabla y no corta ningún texto, es el
// borde derecho de una columna exterior VACÍA (la A del padrón,
// 48 pt, sin texto en ninguna fila): se inserta un racimo sin
// texto en esa regla, y la tabla gana la columna vacía (la rejilla
// queda 48/123/443/119 en vez de 171/443/119). Sin la inserción,
// el borde exterior seguiría siendo el correcto (36,6) pero la
// primera columna absorbería la vacía.
let cadena_exterior = |desde: f32, hacia_izquierda: bool| {
    cadena_exterior_tabla(reglas_v, y_primera, y_ultima, desde, hacia_izquierda)
};
// ¿Comparte esta regla su vano vertical con otra regla de la
// tabla? Una regla de la rejilla dibujada comparte su vano con
// las demás (en el padrón, las 5 reglas del encabezado miden lo
// mismo); una línea suelta en el margen, no.
let comparte_vano = |x_regla: f32| -> bool {
    let propios: Vec<(f32, f32)> = reglas_v
        .iter()
        .filter(|r| (r.x - x_regla).abs() <= 3.0)
        .map(|r| (r.y0, r.y1))
        .collect();
    if propios.is_empty() {
        return false;
    }
    reglas_v.iter().any(|r| {
        (r.x - x_regla).abs() > 3.0
            && r.x >= x0_tabla - 80.0
            && r.x <= x1_tabla + 80.0
            && propios
                .iter()
                .any(|(y0, y1)| (r.y0 - y0).abs() <= 3.0 && (r.y1 - y1).abs() <= 3.0)
    })
};
let min_texto = region
    .iter()
    .flat_map(|l| segmentos_de_linea(l, config.hueco_segmento_min_pt))
    .map(|(x, _)| x)
    .fold(f32::INFINITY, f32::min);
// Columna vacía a la izquierda.
let mut vacia_izq = false;
let izq_cercano = xs_borde_unicos
    .iter()
    .filter(|x| **x <= usadas[0])
    .max_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
    .copied();
if let (Some(exterior), Some(interior)) = (
    cadena_exterior(usadas[0], true),
    izq_cercano.filter(|x| usadas[0] - *x <= 80.0),
) {
    // (v0.92, R143) Con rejilla dibujada la columna vacía ya es
    // una celda de la rejilla: no se inserta otra.
    if bordes_rejilla.is_none()
        && exterior < interior - 1.0
        && interior - exterior >= 12.0
        && interior <= min_texto - 4.0
        && comparte_vano(interior)
    {
        usadas.insert(0, interior);
        soporte.insert(0, 0);
        vacia_izq = true;
    }
}
// Columna vacía a la derecha (simétrica).
let mut vacia_der = false;
let der_cercano = xs_borde_unicos
    .iter()
    .filter(|x| **x >= x1_tabla)
    .min_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
    .copied();
if let (Some(exterior), Some(interior)) = (
    cadena_exterior(x1_tabla, false),
    der_cercano.filter(|x| *x - x1_tabla <= 80.0),
) {
    if bordes_rejilla.is_none()
        && exterior > interior + 1.0
        && exterior - interior >= 12.0
        && interior >= x1_tabla + 4.0
        && comparte_vano(interior)
    {
        usadas.push(interior);
        soporte.push(0);
        vacia_der = true;
    }
}
// El primer racimo puede haber cambiado (columna vacía): el
// borde izquierdo de la tabla se mide desde él.
let x0_tabla = usadas[0];
    RejillaRegion {
        usadas,
        soporte,
        inicios,
        fines,
        xs_borde_unicos,
        bordes_rejilla,
        vacia_izq,
        vacia_der,
        x0_tabla,
        x1_tabla,
        y_primera,
        y_ultima,
    }
}

/// (v0.97, R152) Columna de un segmento por su inicio (antes clausura
/// dentro de `region_a_tabla`; cuerpo verbatim).
fn columna_de_inicio_tabla(limites_col: &[f32], x: f32) -> usize {
    limites_col.iter().filter(|&&l| x >= l).count()
}

/// (v0.97, R152) Filas y celdas ya construidas de una región.
struct FilasRegion<'a> {
    limites_unicos: Vec<f32>,
    limites_col: Vec<f32>,
    encabezado: Option<Vec<Celda>>,
    encabezado_y: Option<f32>,
    filas: Vec<Vec<Celda>>,
    filas_y: Vec<f32>,
    filas_lineas: Vec<Vec<&'a Linea>>,
    rangos_fila: Vec<(f32, f32)>,
    tiene_encabezado: bool,
}

/// (v0.97, R152) Límites de fila y de columna, partido en filas y
/// construcción de celdas (encabezado incluido). Extraído verbatim de
/// `region_a_tabla`; None = sin filas, región rechazada.
#[allow(clippy::too_many_arguments)]
fn filas_y_celdas_region<'a>(
    region: &'a [Linea],
    reglas: &[crate::pdf_entrada::ReglaHorizontal],
    config: &Config,
    usadas: &[f32],
    inicios: &[f32],
    fines: &[f32],
    vacia_izq: bool,
    vacia_der: bool,
    bordes_rejilla: &Option<Vec<f32>>,
    x0_tabla: f32,
    x1_tabla: f32,
    y_primera: f32,
    y_ultima: f32,
    muestras_interlineado: &mut Vec<(f32, f32)>,
) -> Option<FilasRegion<'a>> {
// Límites de fila por los bordes dibujados: se agrupan las reglas por
// su y (tolerancia 1 pt) y se suma la cobertura de todos los
// segmentos de ese nivel. Los bordes de Skia/Chrome se dibujan celda
// a celda (un segmento por celda), así que ningún segmento solo cubre
// la tabla, pero juntos sí. Un borde puede ser parcial: una celda
// fusionada verticalmente no tiene borde interno, así que el borde
// entre sus dos filas solo cubre las demás columnas (p. ej. 58%).
let mut por_nivel: Vec<(f32, Vec<(f32, f32)>)> = Vec::new();
for r in reglas {
    if r.y < y_primera - 40.0 || r.y > y_ultima + 40.0 {
        continue;
    }
    match por_nivel.iter_mut().find(|(y, _)| (r.y - *y).abs() <= 1.0) {
        Some((_, segs)) => segs.push((r.x0, r.x1)),
        None => por_nivel.push((r.y, vec![(r.x0, r.x1)])),
    }
}
let mut limites: Vec<f32> = Vec::new();
for (y, mut segs) in por_nivel {
    segs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    // Unión de los segmentos recortados a la tabla.
    let mut cubierto = 0.0f32;
    let mut cur0 = f32::NEG_INFINITY;
    let mut cur1 = f32::NEG_INFINITY;
    for (a, b) in segs {
        let a = a.max(x0_tabla);
        let b = b.min(x1_tabla);
        if b <= a {
            continue;
        }
        if a <= cur1 {
            cur1 = cur1.max(b);
        } else {
            if cur1 > cur0 {
                cubierto += cur1 - cur0;
            }
            cur0 = a;
            cur1 = b;
        }
    }
    if cur1 > cur0 {
        cubierto += cur1 - cur0;
    }
    let cubre = cubierto / (x1_tabla - x0_tabla).max(1.0);
    if cubre >= 0.4 {
        limites.push(y);
    }
}
limites.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
let mut limites_unicos: Vec<f32> = Vec::new();
for y in limites {
    if limites_unicos
        .last()
        .map(|p| (y - *p).abs() > 1.0)
        .unwrap_or(true)
    {
        limites_unicos.push(y);
    }
}

// Columna de un segmento por su inicio: las columnas ocupan
// intervalos partidos por el punto medio entre dos inicios
// consecutivos. Se asigna el SEGMENTO entero (palabras contiguas)
// por su inicio, no cada fragmento por su centro: el texto de una
// columna ancha cruza el punto medio (p. ej. "Anli Karyme" dentro
// de "Carballido Ordoñez Anli Karyme", que empieza a 114.1) y
// asignar por fragmento lo mandaba a la columna siguiente. El
// inicio de un segmento siempre cae dentro de su columna (el borde
// real está a la derecha del punto medio), y un encabezado centrado
// también empieza a la derecha del punto medio de su columna.
// Se define antes de partir las bandas en filas (v0.13): el
// partido de filas por columnas la necesita.
let mut limites_col: Vec<f32> = (0..usadas.len().saturating_sub(1))
    .map(|k| (usadas[k] + usadas[k + 1]) / 2.0)
    .collect();
// (v0.45, R2b) Límite junto a una columna exterior VACÍA: el
// punto medio entre centros corta por la mitad el encabezado
// centrado de la primera columna con texto («NÚMERO» empieza en
// 112,9 y el límite caía en ~113, así que el encabezado se
// asignaba a la columna vacía, el ancla dejaba de disparar y toda
// la banda salía como una sola fila: la tabla de la p. 1 del
// padrón se degradaba a párrafos). Junto a una columna vacía el
// límite va entre su regla y el primer texto real (a la izquierda)
// o el último texto real (a la derecha), no entre centros:
// `inicios`/`fines` son de los racimos con texto, sin la vacía.
if vacia_izq && !limites_col.is_empty() && !inicios.is_empty() {
    limites_col[0] = (usadas[0] + inicios[0]) / 2.0;
}
if vacia_der && !limites_col.is_empty() && !fines.is_empty() {
    let n = limites_col.len();
    limites_col[n - 1] =
        (fines[fines.len() - 1] + *usadas.last().unwrap_or(&0.0)) / 2.0;
}
// (v0.92, R143) Con rejilla dibujada, el límite entre columnas
// es el borde vertical dibujado, no el punto medio entre
// inicios: un encabezado centrado empieza a la derecha del
// punto medio de su columna y caía en la siguiente.
if let Some(cand) = &bordes_rejilla {
    limites_col = cand[1..cand.len() - 1].to_vec();
}
// (v0.45, R2b) Columna ancla del partido de filas: la primera
// columna CON texto, no la 0: con una columna exterior vacía (la A
// del padrón) ningún segmento cae en la 0 y el ancla nunca
// disparaba: toda la banda salía como una sola fila y la tabla se
// degradaba a párrafos. Sin columna vacía el ancla sigue siendo
// la 0, como antes.
let col_ancla = region
    .iter()
    .flat_map(|l| segmentos_de_linea(l, config.hueco_segmento_min_pt))
    .map(|(x, _)| columna_de_inicio_tabla(&limites_col, x))
    .min()
    .unwrap_or(0);

let mut filas_lineas: Vec<Vec<&Linea>> = Vec::new();
// Rango vertical (y0, y1) de cada fila de `filas_lineas` (paralelo):
// en el camino con bordes, la banda entre dos límites; sin bordes,
// la banda de sus líneas. Sirve para asignar el sombreado de la
// celda desde los rellenos del PDF.
let mut rangos_fila: Vec<(f32, f32)> = Vec::new();
if limites_unicos.len() >= 2 {
    let nb = limites_unicos.len() - 1;
    let mut por_banda: Vec<Vec<&Linea>> = vec![Vec::new(); nb];
    for linea in region {
        let mut banda = 0usize;
        for (k, lim) in limites_unicos.iter().enumerate() {
            if *lim <= linea.y + 0.5 {
                banda = k;
            }
        }
        if banda >= nb {
            banda = nb - 1;
        }
        por_banda[banda].push(linea);
    }
    // Dentro de cada banda, la línea base principal es la de la
    // sub-línea con más segmentos. Una sub-línea 0.3-1.5 pt POR ENCIMA
    // de esa base es la continuación de una celda fusionada de la fila
    // anterior (su texto está centrado entre dos filas).
    for (_k, banda) in por_banda.into_iter().enumerate() {
        if banda.is_empty() {
            continue;
        }
        let max_segs = banda
            .iter()
            .map(|l| segmentos_de_linea(l, config.hueco_segmento_min_pt).len())
            .max()
            .unwrap_or(0);
        let base = banda
            .iter()
            .filter(|l| segmentos_de_linea(l, config.hueco_segmento_min_pt).len() == max_segs)
            .map(|l| l.y)
            .fold(f32::INFINITY, f32::min);
        let mut arriba: Vec<&Linea> = Vec::new();
        let mut aqui: Vec<&Linea> = Vec::new();
        for l in banda {
            if l.y < base - 0.3 && l.y >= base - 1.5 {
                arriba.push(l);
            } else {
                aqui.push(l);
            }
        }
        if !arriba.is_empty() {
            if let Some(ult) = filas_lineas.last_mut() {
                ult.extend(arriba);
            } else {
                aqui.splice(0..0, arriba);
            }
        }
        if !aqui.is_empty() {
            // v0.13: una banda puede tener varias filas lógicas.
            // Las tablas booktabs de LaTeX solo tienen 3 reglas
            // (arriba, medio, abajo) para 6 filas: antes toda la
            // banda de datos salía como UNA fila (la Tabla 1 del
            // arXiv 2501.05722v1: 2 filas en vez de 6). Se parten
            // las líneas de la banda en filas por columnas. Una
            // línea abre fila nueva si choca con la fila actual,
            // no es continuación estricta (texto envuelto: sus
            // columnas son subconjunto estricto de la fila) y trae
            // un segmento en la columna ancla cuando la fila actual
            // ya tiene uno: la columna ancla es la primera con
            // texto (la hora en el programa del simposio, el número
            // en las tablas del arXiv). Sin el ancla, el título de una
            // conferencia ("“Dos momentos...") que empieza POR
            // ENCIMA de su hora ("09:45") se partía en su propia
            // fila; y con un umbral de hueco se partían las celdas
            // envueltas (la línea envuelta y la fila siguiente
            // miden lo mismo, 19.8 pt a 8.5 pt). Dos líneas
            // complementarias (sin columnas en común, como las dos
            // del encabezado) son la misma fila.
            let mut inicio_fila = 0usize;
            let mut cols_fila: HashSet<usize> = HashSet::new();
            for (idx, linea) in aqui.iter().enumerate() {
                let cols: HashSet<usize> = segmentos_de_linea(linea, config.hueco_segmento_min_pt)
                    .into_iter()
                    .map(|(x, _)| columna_de_inicio_tabla(&limites_col, x))
                    .collect();
                let choca = !cols.is_disjoint(&cols_fila);
                let subconjunto_estricto = !cols.is_empty()
                    && cols.is_subset(&cols_fila)
                    && cols.len() < cols_fila.len();
                // (v0.47, WD) La fila actual tiene que llevar
                // ya un segmento fuera de la columna ancla para
                // que la línea siguiente abra fila nueva: si la
                // fila solo lleva la columna ancla, la línea es
                // la continuación envuelta de esa celda, no otra
                // fila (la boleta: «PROMEDIO» y «FINAL» son dos
                // renglones de la misma celda envuelta, a 5,4 pt,
                // y salían como dos filas). Una fila nueva real
                // llega con la fila anterior ya completa en sus
                // demás columnas; el caso de dos filas seguidas
                // con solo la columna ancla en una banda sin
                // reglas no se da en tablas con bordes, que es
                // donde vive este partido.
                let fila_con_otras_columnas =
                    cols_fila.iter().any(|c| *c != col_ancla);
                let nueva_fila = idx > inicio_fila
                    && choca
                    && !subconjunto_estricto
                    && cols.contains(&col_ancla)
                    && cols_fila.contains(&col_ancla)
                    && fila_con_otras_columnas;
                if nueva_fila {
                    // (v0.43, padrón) El rango de la fila es el de
                    // SUS líneas (±6 pt, como en el camino sin
                    // bordes), no el de toda la banda: una banda
                    // con varias filas lógicas (p. ej. la tabla
                    // del padrón: solo 2 reglas horizontales, la
                    // banda del encabezado, para 38 filas) daba a
                    // todas las filas el rango de la banda y el
                    // sombreado se medía contra el relleno del
                    // encabezado: todas las celdas de datos salían
                    // grises aunque en el PDF son blancas.
                    rangos_fila.push(rango_de_fila(&aqui[inicio_fila..idx]));
                    filas_lineas.push(aqui[inicio_fila..idx].to_vec());
                    inicio_fila = idx;
                    cols_fila.clear();
                }
                cols_fila.extend(cols);
            }
            rangos_fila.push(rango_de_fila(&aqui[inicio_fila..]));
            filas_lineas.push(aqui[inicio_fila..].to_vec());
        }
    }
} else {
    // Umbral de corte de fila por estadísticas: el hueco típico de la
    // región (su mediana) es el paso entre renglones de la tabla; un
    // hueco mayor es otra fila. El umbral fijo de 1.6×tam mediano
    // colapsaba las tablas densas (paso 14.25 pt con fuente de 11 pt).
    let mut huecos: Vec<f32> = region
        .windows(2)
        .map(|w| w[1].y - w[0].y)
        .collect();
    huecos.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mediana_hueco = huecos.get(huecos.len() / 2).copied().unwrap_or(0.0);
    let mut tamanos: Vec<f32> = region.iter().map(|l| l.tamano).collect();
    tamanos.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let tam_mediano = tamanos[tamanos.len() / 2].max(6.0);
    let umbral_fila = (1.08 * tam_mediano).max(0.70 * mediana_hueco).max(4.0);
    let mut actual: Vec<&Linea> = Vec::new();
    for linea in region {
        if let Some(prev) = actual.last() {
            if linea.y - prev.y > umbral_fila {
                let y0 = actual.first().map(|l| l.y).unwrap_or(0.0) - 6.0;
                let y1 = actual
                    .last()
                    .map(|l| l.y + l.tamano)
                    .unwrap_or(0.0)
                    + 6.0;
                rangos_fila.push((y0, y1));
                filas_lineas.push(std::mem::take(&mut actual));
            }
        }
        actual.push(linea);
    }
    if !actual.is_empty() {
        let y0 = actual.first().map(|l| l.y).unwrap_or(0.0) - 6.0;
        let y1 = actual.last().map(|l| l.y + l.tamano).unwrap_or(0.0) + 6.0;
        rangos_fila.push((y0, y1));
        filas_lineas.push(actual);
    }
}
if filas_lineas.is_empty() {
    depurar_region("ninguna:filas-lineas-vacias", region);
    return None;
}

// La primera fila es el encabezado si su primera línea tiene 2+ segmentos.
let primera_linea = filas_lineas[0][0];
let segs_primera = segmentos_de_linea(primera_linea, config.hueco_segmento_min_pt);
let tiene_encabezado = segs_primera.len() >= 2;
let resto_filas: &[Vec<&Linea>] = if tiene_encabezado {
    &filas_lineas[1..]
} else {
    &filas_lineas
};
depurar_region(
    &format!(
        "filas: n_filas_lineas={} tiene_encabezado={} segs_primera={} n_resto={} limites={}",
        filas_lineas.len(),
        tiene_encabezado,
        segs_primera.len(),
        resto_filas.len(),
        limites_unicos.len()
    ),
    region,
);
if resto_filas.is_empty() && !tiene_encabezado {
    depurar_region("ninguna:resto-vacio-sin-encabezado", region);
    return None;
}

// Columna de un segmento por su inicio (definida arriba, antes de
// partir las bandas en filas).

// Construye celdas: por cada fila y columna, las líneas de esa columna.
// Además mide el interlineado real del PDF: el hueco entre dos líneas
// seguidas de una misma celda (6-30 pt) es el interlineado del
// documento; se registra con el tamaño de fuente para la mediana.
let mut construir_fila = |lineas_fila: &[&Linea]| -> Vec<Celda> {
    let mut celdas: Vec<Celda> = vec![Celda::vacia(); usadas.len()];
    let mut ultima_y: Vec<Option<f32>> = vec![None; usadas.len()];
    for linea in lineas_fila {
        // Fragmentos de la línea repartidos por columna: el segmento
        // entero va a la columna de su inicio (ver columna_de_inicio).
        let mut por_col: Vec<Vec<Fragmento>> = vec![Vec::new(); usadas.len()];
        for (x_ini, frags) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
            let col = columna_de_inicio_tabla(&limites_col, x_ini);
            por_col[col].extend(frags);
        }
        for (ci, frags) in por_col.iter().enumerate() {
            if frags.is_empty() {
                continue;
            }
            if let Some(y0) = ultima_y[ci] {
                let hueco = linea.y - y0;
                if (6.0..=30.0).contains(&hueco) && linea.tamano >= 6.0 {
                    muestras_interlineado.push((hueco, linea.tamano));
                }
            }
            ultima_y[ci] = Some(linea.y);
            let fin_x = frags
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max);
            celdas[ci].fin_x = celdas[ci].fin_x.max(fin_x);
            let sub = Linea {
                fragmentos: frags.clone(),
                x: frags[0].x,
                y: linea.y,
                tamano: linea.tamano,
                capitular: None,
            };
            let x0_linea = frags
                .iter()
                .map(|f| f.x)
                .fold(f32::INFINITY, f32::min);
            celdas[ci].lineas.push(sub.corridas(config));
            celdas[ci].lineas_x.push((x0_linea, fin_x));
            celdas[ci].lineas_y.push(linea.y);
        }
    }
    celdas
};

let encabezado = if tiene_encabezado {
    Some(construir_fila(&filas_lineas[0]))
} else {
    None
};
let encabezado_y = if tiene_encabezado {
    Some(filas_lineas[0][0].y)
} else {
    None
};
let mut filas: Vec<Vec<Celda>> = Vec::new();
let mut filas_y: Vec<f32> = Vec::new();
for lineas_fila in resto_filas {
    if lineas_fila.is_empty() {
        continue;
    }
    filas_y.push(lineas_fila[0].y);
    filas.push(construir_fila(lineas_fila));
}
if filas.is_empty() {
    depurar_region("ninguna:filas-vacias", region);
    return None;
}
    Some(FilasRegion {
        limites_unicos,
        limites_col,
        encabezado,
        encabezado_y,
        filas,
        filas_y,
        filas_lineas,
        rangos_fila,
        tiene_encabezado,
    })
}

/// (v0.97, R152) Rechazo por texto duplicado en dos columnas y celdas
/// combinadas horizontales (gridSpan) y verticales (vMerge). Extraído
/// verbatim de `region_a_tabla`; None = texto corrido duplicado,
/// región rechazada. Devuelve la extensión del texto por columna.
#[allow(clippy::too_many_arguments)]
fn combinadas_region(
    region: &[Linea],
    reglas: &[crate::pdf_entrada::ReglaHorizontal],
    reglas_v: &[crate::pdf_entrada::ReglaVertical],
    config: &Config,
    usadas: &[f32],
    limites_col: &[f32],
    xs_borde_unicos: &[f32],
    bordes_rejilla: &Option<Vec<f32>>,
    encabezado: &mut Option<Vec<Celda>>,
    encabezado_y: Option<f32>,
    filas: &mut Vec<Vec<Celda>>,
    filas_y: &[f32],
) -> Option<(Vec<f32>, Vec<f32>)> {
// v0.13: una "tabla" cuyas filas repiten el mismo texto largo en
// dos celdas es texto corrido a dos columnas, no una tabla. El
// artículo 2501.05722v1, sección 2.3, salía como tabla 11×2 con el
// párrafo duplicado en ambas columnas (el Word traía 85 palabras
// de más). Se degrada a párrafos, donde el texto sale una sola vez.
// El umbral (>25 caracteres) evita falsos positivos: en una tabla
// real las celdas de una fila dicen cosas distintas; los valores
// cortos repetidos ("Sí", "0") son normales y no cuentan.
{
    let texto_celda = |celdas: &[Celda]| -> Vec<String> {
        celdas
            .iter()
            .map(|c| {
                c.lineas
                    .iter()
                    .flatten()
                    .map(|corrida| corrida.texto.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    };
    let fila_duplicada = |textos: &[String]| -> bool {
        let largos: Vec<&str> = textos
            .iter()
            .map(|t| t.trim())
            .filter(|t| t.chars().count() > 25)
            .collect();
        for i in 0..largos.len() {
            for j in i + 1..largos.len() {
                if largos[i] == largos[j] {
                    return true;
                }
            }
        }
        false
    };
    let mut filas_totales = 0usize;
    let mut filas_duplicadas = 0usize;
    if let Some(enc) = &encabezado {
        filas_totales += 1;
        if fila_duplicada(&texto_celda(enc)) {
            filas_duplicadas += 1;
        }
    }
    for fila in filas.iter() {
        filas_totales += 1;
        if fila_duplicada(&texto_celda(fila)) {
            filas_duplicadas += 1;
        }
    }
    if filas_totales >= 2 && filas_duplicadas * 2 > filas_totales {
        depurar_region(
            &format!(
                "ninguna:filas-duplicadas totales={} duplicadas={}",
                filas_totales, filas_duplicadas
            ),
            region,
        );
        return None;
    }
}

// Extensión del texto por columna (para anchos y para gridSpan):
// el segmento entero va a la columna de su inicio.
let mut min_inicio: Vec<f32> = vec![f32::MAX; usadas.len()];
let mut max_fin: Vec<f32> = vec![0.0; usadas.len()];
for linea in region {
    for (x_ini, frags) in segmentos_de_linea(linea, config.hueco_segmento_min_pt) {
        let col = columna_de_inicio_tabla(&limites_col, x_ini);
        for frag in &frags {
            min_inicio[col] = min_inicio[col].min(frag.x);
            max_fin[col] = max_fin[col].max(frag.x + frag.ancho);
        }
    }
}

// Celdas combinadas horizontales (gridSpan): una celda cuyo texto se
// extiende sobre la columna siguiente, que está vacía en esa fila, o
// entre cuyas columnas no hay borde vertical dibujado que cubra la
// fila (el texto corto de una celda fusionada no llega a delatarla).
// Las posiciones x de los bordes verticales dibujados
// (`xs_borde_unicos`) se calcularon arriba, antes de partir las
// filas, porque R2b las necesita para la columna exterior vacía.
// ¿Hay borde vertical dibujado entre las columnas a y b (originales)
// que cubra la línea base y? None = no se puede saber (tabla sin
// bordes dibujados); Some(true/false) = hay/no hay borde.
// (v0.45, R2c) El borde se busca a partir del fin del texto DE
// ESTA FILA (`fin_fila`), no del máximo de toda la tabla: con el
// máximo global el rango [max_fin[a]−4, min_inicio[b]+4] salía
// vacío ([489, 400] en el padrón, porque el nombre más largo
// termina en 493 y la columna fantasma empieza en 396) y
// `por_borde` no disparaba nunca, así que el nombre corto no
// abarcaba la columna vecina vacía aunque no hubiera ningún borde
// dibujado entre ambas.
let hay_borde_entre = |_a: usize, b: usize, y: f32, fin_fila: f32| -> Option<bool> {
    if xs_borde_unicos.is_empty() {
        return None;
    }
    let lo = fin_fila - 4.0;
    let hi = min_inicio[b] + 4.0;
    let bx = xs_borde_unicos
        .iter()
        .find(|x| **x >= lo && **x <= hi)?;
    Some(
        reglas_v
            .iter()
            .any(|r| (r.x - bx).abs() <= 3.0 && r.y0 <= y + 2.0 && r.y1 >= y - 2.0),
    )
};
let mut filas_con_y: Vec<(&mut Vec<Celda>, f32)> = Vec::new();
for (fila, y) in filas.iter_mut().zip(filas_y.iter()) {
    filas_con_y.push((fila, *y));
}
if let (Some(enc), Some(y)) = (encabezado.as_mut(), encabezado_y) {
    filas_con_y.push((enc, y));
}
// (v0.92, R143) Sin vertical dibujada en la banda de la fila
// entre dos columnas de la rejilla, son la misma celda: el
// gridSpan se deriva de los bordes reales, no de la extensión
// del texto. Vale en los dos sentidos: el texto centrado en su
// celda combinada puede caer en la columna de la derecha (con
// la vacía a su izquierda) o en la de la izquierda (vacía a su
// derecha); antes solo se fusionaba hacia la derecha y solo si
// el texto se extendía, así que el encabezado centrado perdía
// el span y aparecían columnas fantasma.
let sin_vertical_en_banda = |col_derecha: usize, y: f32| -> bool {
    match &bordes_rejilla {
        Some(cand) if col_derecha >= 1 && col_derecha < cand.len() => {
            let bx = cand[col_derecha];
            !reglas_v
                .iter()
                .any(|r| (r.x - bx).abs() <= 3.0 && r.y0 <= y + 2.0 && r.y1 >= y - 2.0)
        }
        _ => false,
    }
};
for (fila, y_fila) in filas_con_y {
    // Columna original de cada celda (la fila se acorta al fusionar).
    let mut orig: Vec<usize> = (0..fila.len()).collect();
    let mut i = 0;
    while i + 1 < fila.len() {
        let col_siguiente = orig[i + 1];
        let por_extension = fila[i].tiene_texto()
            && !fila[i + 1].tiene_texto()
            && fila[i].fin_x > usadas[col_siguiente] + 4.0;
        let por_borde = fila[i].tiene_texto()
            && !fila[i + 1].tiene_texto()
            && (matches!(
                hay_borde_entre(orig[i], col_siguiente, y_fila, fila[i].fin_x),
                Some(false)
            ) || sin_vertical_en_banda(col_siguiente, y_fila));
        if por_extension || por_borde {
            fila[i].grid_span += fila[i + 1].grid_span;
            fila.remove(i + 1);
            orig.remove(i + 1);
            // No se avanza i: la celda puede abarcar más columnas.
        } else if !fila[i].tiene_texto()
            && fila[i + 1].tiene_texto()
            && sin_vertical_en_banda(col_siguiente, y_fila)
        {
            // La vacía de la izquierda y el texto de la derecha
            // son la misma celda combinada: el texto pasa a la
            // celda que empieza en la columna de la izquierda.
            let derecha = fila.remove(i + 1);
            orig.remove(i + 1);
            fila[i].grid_span += derecha.grid_span;
            fila[i].lineas = derecha.lineas;
            fila[i].lineas_x = derecha.lineas_x;
            fila[i].lineas_y = derecha.lineas_y;
            fila[i].fin_x = derecha.fin_x;
            // Puede abarcar también hacia la izquierda o la
            // derecha: se reexamina desde la celda anterior.
            i = i.saturating_sub(1);
        } else {
            i += 1;
        }
    }
}
// Celdas combinadas verticales (vMerge): una fila cuya celda está vacía
// pero la de arriba tiene texto y la fila tiene contenido en otras
// columnas (la celda de arriba abarca ambas filas).
// (v0.92, R142) Qué pasa: «Total» de UNA línea sobre dos filas
// salía sin vMerge, con la celda de abajo vacía y suelta; por
// qué: la fusión exigía celda superior de 2+ líneas. La señal
// real es la ausencia de regla horizontal dibujada sobre esa
// columna entre las dos filas, cuando la regla SÍ cubre las
// demás columnas (regla parcial): sin esa evidencia, una celda
// vacía bajo un texto de una línea en una tabla sin rejilla es
// solo una celda vacía y no se fusiona. La celda de 2+ líneas
// conserva el camino de siempre. Las celdas se emparejan por su
// columna real (inicio según gridSpan), no por su posición en
// la fila: con un span en la fila de arriba, la posición ya no
// es la columna.
for r in 1..filas.len() {
    if !filas[r].iter().any(|cel| cel.tiene_texto()) {
        continue;
    }
    // (columna de inicio, índice de celda) de cada fila.
    let inicios_de = |fila: &[Celda]| -> Vec<(usize, usize)> {
        let mut col = 0usize;
        let mut v = Vec::new();
        for (idx, celda) in fila.iter().enumerate() {
            v.push((col, idx));
            col += celda.grid_span.max(1) as usize;
        }
        v
    };
    let arriba_idx = inicios_de(&filas[r - 1]);
    let abajo_idx = inicios_de(&filas[r]);
    for (col, c) in abajo_idx {
        if filas[r][c].tiene_texto() {
            continue;
        }
        let Some(&(_, ca)) = arriba_idx.iter().find(|(co, _)| *co == col) else {
            continue;
        };
        if filas[r - 1][ca].grid_span != filas[r][c].grid_span {
            continue;
        }
        // (v0.47, WD) La fusión vertical solo procede si la celda
        // de arriba no está cerrada por abajo: si hay una regla
        // horizontal dibujada entre las dos filas que cubra el
        // vano de la celda, la celda de arriba termina ahí y la
        // de abajo es otra celda vacía, no su continuación. Sin
        // esta guarda, una celda de encabezado de 2 líneas (el
        // nombre envuelto de un campo) se fusionaba hacia abajo
        // por todas las filas de datos y su sombreado teñía toda
        // la columna (la boleta: «SABERES Y PENSAMIENTO
        // CIENTÍFICO» teñía de amarillo la columna entera; entre
        // el encabezado y la fila 1er hay una regla dibujada que
        // cierra la celda). Si la tabla no trae reglas dibujadas,
        // la guarda no se aplica y la fusión sigue como antes.
        let y_arriba = filas[r - 1][ca]
            .lineas_y
            .last()
            .copied()
            .unwrap_or(filas_y[r - 1]);
        let (mut xmin, mut xmax) = (f32::INFINITY, 0.0f32);
        for (x0, x1) in &filas[r - 1][ca].lineas_x {
            xmin = xmin.min(*x0);
            xmax = xmax.max(*x1);
        }
        // Vano de la columna según la rejilla dibujada, si la
        // hay: la regla parcial se mide contra la columna, no
        // contra el texto (un texto corto centrado deja hueco
        // por el que la regla de la vecina parecería cerrarla).
        let (vx0, vx1) = match &bordes_rejilla {
            Some(cand) if col + 1 < cand.len() => {
                let fin_col = col + filas[r][c].grid_span.max(1) as usize;
                (cand[col], cand[fin_col.min(cand.len() - 1)])
            }
            _ if xmin.is_finite() => (xmin - 4.0, xmax + 4.0),
            _ => (f32::INFINITY, 0.0),
        };
        let cerrada_por_abajo = vx0.is_finite()
            && reglas.iter().any(|rg| {
                rg.y > y_arriba
                    && rg.y < filas_y[r]
                    && rg.x1 >= vx0 + 4.0
                    && rg.x0 <= vx1 - 4.0
                    && rg.x1.min(vx1) - rg.x0.max(vx0) >= 0.5 * (vx1 - vx0).max(1.0)
            });
        if cerrada_por_abajo {
            continue;
        }
        // (v0.92, R142) Evidencia para la celda de una línea: una
        // regla horizontal entre las filas que cubre otra parte
        // de la tabla pero no esta columna (regla parcial).
        let regla_parcial = reglas.iter().any(|rg| {
            rg.y > y_arriba
                && rg.y < filas_y[r]
                && (rg.x0 < vx0 - 4.0 || rg.x1 > vx1 + 4.0)
                && rg.x1 - rg.x0 >= 40.0
        });
        match filas[r - 1][ca].v_merge {
            VMerge::Continuacion => {
                filas[r][c].v_merge = VMerge::Continuacion;
            }
            _ if filas[r - 1][ca].tiene_texto()
                && (filas[r - 1][ca].lineas.len() >= 2 || regla_parcial) =>
            {
                filas[r - 1][ca].v_merge = VMerge::Inicio;
                filas[r][c].v_merge = VMerge::Continuacion;
            }
            _ => {}
        }
    }
}
    Some((min_inicio, max_fin))
}

/// (v0.97, R152) Anchos de columna desde los bordes dibujados,
/// sombreado y centrado de cada celda y alineación por columna.
/// Extraído verbatim de `region_a_tabla`; devuelve (bordes, anchos).
#[allow(clippy::too_many_arguments)]
fn anchos_sombreado_alineacion_region(
    reglas_v: &[crate::pdf_entrada::ReglaVertical],
    rellenos: &[crate::pdf_entrada::Relleno],
    degradados: &[crate::pdf_entrada::Degradado],
    ancho_pagina: f32,
    config: &Config,
    usadas: &[f32],
    x1_tabla: f32,
    y_primera: f32,
    y_ultima: f32,
    bordes_rejilla: &Option<Vec<f32>>,
    xs_borde_unicos: &[f32],
    min_inicio: &[f32],
    max_fin: &[f32],
    encabezado: &mut Option<Vec<Celda>>,
    filas: &mut Vec<Vec<Celda>>,
    tiene_encabezado: bool,
    rangos_fila: &[(f32, f32)],
) -> (Vec<f32>, Vec<f32>) {
// Anchos de columna: el borde entre dos columnas es la línea
// vertical dibujada más cercana al hueco entre sus textos; el
// borde exterior es la línea más exterior de la cadena (R2b, ver
// arriba), no la más cercana al primer racimo. Si no hay línea
// dibujada en ese hueco, el punto medio entre el final del texto
// izquierdo y el inicio del derecho (con topes para no invadir la
// columna siguiente). Así la columna queda tan ancha como sus
// celdas reales: la línea de fondo de la página no cuenta (queda
// fuera del texto por más de 80 pt).
let mut bordes: Vec<f32> = Vec::new();
match cadena_exterior_tabla(reglas_v, y_primera, y_ultima, usadas[0], true) {
    Some(x) => bordes.push(x),
    None => bordes.push((usadas[0] - 6.0).max(0.0)),
}
for i in 0..usadas.len() - 1 {
    let medio = (max_fin[i] + min_inicio[i + 1]) / 2.0;
    let cerca = xs_borde_unicos
        .iter()
        .filter(|x| **x >= max_fin[i] - 4.0 && **x <= min_inicio[i + 1] + 4.0)
        .min_by(|a, b| {
            (*a - medio)
                .abs()
                .partial_cmp(&(*b - medio).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .copied();
    match cerca {
        Some(x) => bordes.push(x),
        None => {
            let mut borde = medio;
            let tope = min_inicio[i + 1] - 4.0;
            if borde > tope {
                borde = tope;
            }
            let minimo = usadas[i] + 12.0;
            if borde < minimo {
                borde = minimo;
            }
            bordes.push(borde);
        }
    }
}
match cadena_exterior_tabla(reglas_v, y_primera, y_ultima, x1_tabla, false) {
    Some(x) => bordes.push(x),
    _ => {
        let mut derecha = max_fin[usadas.len() - 1] + 6.0;
        let tope_derecho = ancho_pagina - 36.0;
        if derecha > tope_derecho {
            derecha = tope_derecho;
        }
        bordes.push(derecha);
    }
}

// (v0.92, R143) Con rejilla dibujada, los bordes de columna
// son los de la rejilla (el punto medio entre textos corría el
// borde de la celda combinada: su texto centrado termina dentro
// de la columna siguiente y el medio caía dentro de ella). Los
// exteriores solo se ensanchan si la cadena de R2b encuentra un
// borde claramente más fuera (columna exterior vacía cuya
// vertical no cubría la mitad de la región).
if let Some(cand) = &bordes_rejilla {
    if cand.len() == bordes.len() {
        let izq = bordes[0].min(cand[0]);
        let der = bordes[bordes.len() - 1].max(*cand.last().unwrap());
        bordes = cand.clone();
        if izq < cand[0] - 12.0 {
            bordes[0] = izq;
        }
        let n = bordes.len();
        if der > cand[n - 1] + 12.0 {
            bordes[n - 1] = der;
        }
    }
}

// (v0.47, WB-1) Columnas de pie: una columna cuya primera
// celda con texto empieza por un pie de figura/tabla («Figura
// 23.5. ...») es la columna del pie, no una columna de datos:
// el pie fue absorbido por la región de la tabla y sus celdas
// nunca llevan sombreado de celda. Su fondo ya lo da, una sola
// vez, la forma anclada a su párrafo recortada a su tramo
// medido (WA-1); el w:shd de la celda pinta TODA la celda (más
// ancha y más alta que el pie: en la tabla estelar del Cosmos
// la banda se extendía ~60 pt más allá del texto del pie y
// ~47 pt por debajo, hasta el borde derecho). La primera celda
// con texto de cada columna decide; se mira antes de asignar.
let mut columnas_pie: Vec<bool> = vec![false; usadas.len()];
{
    let mut vista: Vec<bool> = vec![false; usadas.len()];
    let mut revisar = |celdas: &[Celda]| {
        let mut col = 0usize;
        for celda in celdas {
            let span = celda.grid_span.max(1) as usize;
            if col < vista.len() && !vista[col] && celda.tiene_texto() {
                vista[col] = true;
                let primera: String = celda
                    .lineas
                    .iter()
                    .map(|l| {
                        l.iter()
                            .map(|c| c.texto.as_str())
                            .collect::<String>()
                    })
                    .find(|t| !t.trim().is_empty())
                    .unwrap_or_default();
                if es_inicio_pie(&primera) {
                    for k in col..(col + span).min(columnas_pie.len()) {
                        columnas_pie[k] = true;
                    }
                }
            }
            col += span;
        }
    };
    if let Some(enc) = encabezado.as_ref() {
        revisar(enc);
    }
    for fila in filas.iter() {
        revisar(fila);
    }
}

// Sombreado y centrado de cada celda, desde los rellenos reales del
// PDF y la posición del texto en su celda. Solo se sombrea si un
// relleno cubre al menos la mitad de la celda; si el PDF no trae
// rellenos, la tabla no lleva fondo (nunca se inventa). Un
// degradado de fondo se aproxima con su color dominante.
// Devuelve el relleno candidato de la celda (≥50% de cobertura),
// lo lleve o no como sombreado: R2 lo usa para las celdas vacías.
let asignar = |celda: &mut Celda, col: usize, rango: (f32, f32)| -> Option<String> {
    let span = celda.grid_span.max(1) as usize;
    let cx0 = bordes.get(col).copied().unwrap_or(0.0);
    let cx1 = bordes
        .get(col + span)
        .copied()
        .unwrap_or(*bordes.last().unwrap_or(&0.0));
    // Primero se unen las líneas envueltas de la celda, para que el
    // centrado y el sombreado se midan sobre los párrafos reales.
    unir_lineas_envueltas(celda, cx1 - cx0);
    // (v0.43, padrón) El solape se mide contra la EXTENSIÓN DEL
    // TEXTO de la celda (primera baseline − tamaño … última
    // baseline + descendentes), no contra el rango acolchado de
    // la fila (±6 pt): el acolchado diluía el ratio por debajo
    // del 50% aunque el relleno cubriera todo el texto (el
    // encabezado del padrón: relleno de 19,9 pt sobre un rango de
    // 27,5 pt → 39% y se perdía su gris real). Sin líneas, el
    // rango es la EXTENSIÓN DEL TEXTO DE LA FILA (la que pasa el
    // llamador): una celda vacía comparte la banda de texto de
    // sus hermanas, y contra el rango acolchado su ratio salía
    // 0,39 y el candidato se perdía (R2).
    let (y0, y1) = extension_texto_celda(celda).unwrap_or(rango);
    let area = (cx1 - cx0).max(1.0) * (y1 - y0).max(1.0);
    let mut mejor: Option<(f32, String)> = None;
    for r in rellenos {
        // (v0.42, punto 8) Como en el sombreado de párrafo: el
        // fondo se mide con el rectángulo como se pintó, no con
        // la caja recortada por el CropBox; si no, una celda
        // cuyo texto vive por encima del borde visible perdía
        // su fondo y su texto claro se oscurecía.
        let (rx0, ry0, rx1, ry1) = rect_pintado_relleno(r);
        let ix0 = rx0.max(cx0);
        let ix1 = rx1.min(cx1);
        let iy0 = ry0.max(y0);
        let iy1 = ry1.min(y1);
        if ix1 <= ix0 || iy1 <= iy0 {
            continue;
        }
        let solape = (ix1 - ix0) * (iy1 - iy0);
        if mejor.as_ref().map(|(m, _)| solape > *m).unwrap_or(true) {
            mejor = Some((solape, r.hex()));
        }
    }
    // Devuelve el relleno candidato (≥50% de la celda) aunque la
    // celda no lleve texto: el post-pase R2 lo usa para heredar el
    // sombreado de la fila a la celda vacía.
    // (v0.47, WB-1) Columna de pie: sin sombreado de celda ni
    // candidato (para que R2 tampoco lo herede a las vecinas
    // vacías): su fondo es la forma anclada al pie (WA-1).
    // (v0.47, WB-3) La celda queda marcada como pie: el post-pase
    // de texto claro no oscurece su texto (blanco sobre la forma).
    let es_pie = col < columnas_pie.len() && columnas_pie[col];
    celda.es_pie = es_pie;
    let mut candidato: Option<String> = None;
    if !es_pie {
        if let Some((solape, hex)) = mejor {
            if solape / area >= 0.5 {
                candidato = Some(hex.clone());
                // El relleno solo es fondo de la celda si la celda trae
                // texto que se lea sobre él (v0.20): sin texto o con
                // texto negro sobre azul, el rectángulo es el fondo de
                // la figura de al lado, no de la celda.
                let (hay_texto, color_texto) = texto_y_color(&celda.lineas);
                if fondo_valido_para_texto(&hex, color_texto, hay_texto) {
                    celda.sombreado = Some(hex);
                }
            }
        }
    }
    // Sin relleno sólido, un degradado que cubra la celda se
    // aproxima con su color dominante.
    if !es_pie && celda.sombreado.is_none() {
        if let Some(hex) = sombreado_de_area(cx0, y0, cx1, y1, degradados, config) {
            if candidato.is_none() {
                candidato = Some(hex.clone());
            }
            let (hay_texto, color_texto) = texto_y_color(&celda.lineas);
            if fondo_valido_para_texto(&hex, color_texto, hay_texto) {
                celda.sombreado = Some(hex);
            }
        }
    }
    // Centrado: todas las líneas con texto van centradas en la
    // celda, es decir, con márgenes simétricos a izquierda y
    // derecha (diferencia de 6 pt o menos) y sin empezar pegadas
    // al borde izquierdo. La distancia al centro no basta: un
    // nombre largo que llena su celda tiene el centro cerca del
    // centro de la celda sin estar centrado.
    let mut con_texto = 0usize;
    let mut centradas = 0usize;
    for (lx0, lx1) in &celda.lineas_x {
        if *lx1 <= *lx0 {
            continue;
        }
        con_texto += 1;
        let margen_izq = lx0 - cx0;
        let margen_der = cx1 - lx1;
        if (margen_izq - margen_der).abs() <= 6.0 && margen_izq > 3.0 {
            centradas += 1;
        }
    }
    celda.centrado = con_texto > 0 && centradas == con_texto;
    // (v0.49, W2) Celda de pie: su texto conserva su alineación
    // y su sangría medidas en el PDF — nunca se centra (el
    // centrado se mide contra la columna y la columna del pie es
    // más estrecha que la forma de fondo que lo cubre: un texto
    // casi simétrico en su columna sale centrado y, al escalar el
    // escritor la tabla para que quepa en el área de texto, su
    // primera letra empieza a la izquierda del borde de la forma
    // y queda sobre blanco, invisible) y empieza donde empezaba
    // respecto al borde izquierdo de su columna (la sangría
    // medida: el inicio de la línea con texto más a la izquierda
    // menos el borde izquierdo de la columna).
    if es_pie {
        celda.centrado = false;
        let mut sangria = f32::MAX;
        for (lx0, lx1) in &celda.lineas_x {
            if *lx1 > *lx0 {
                sangria = sangria.min(lx0 - cx0);
            }
        }
        celda.sangria_izquierda_pt = if sangria == f32::MAX {
            0.0
        } else {
            sangria.max(0.0)
        };
    }
    candidato
};
if let Some(enc) = encabezado.as_mut() {
    // (v0.45, R2) La celda vacía se mide contra la extensión del
    // texto de su fila, no contra el rango acolchado (ver
    // `extension_texto_fila`): sin esto el encabezado del padrón
    // dejaba 740 huecos blancos en la columna vacía.
    let rango = extension_texto_fila(enc).unwrap_or(rangos_fila[0]);
    let mut col = 0usize;
    let mut candidatos: Vec<Option<String>> = Vec::new();
    for celda in enc.iter_mut() {
        candidatos.push(asignar(celda, col, rango));
        col += celda.grid_span.max(1) as usize;
    }
    heredar_sombreado_vacias(enc, &candidatos);
}
// (v0.45, WC) Encabezado con etiqueta centrada sobre varias
// columnas: la etiqueta de una columna ancha va centrada sobre
// la unión de su celda y las vecinas VACÍAS del encabezado (el
// «NOMBRE» del padrón va centrado sobre la columna real, pero su
// celda es la columna fantasma de 184 pt y en ella no centra;
// su vecina izquierda del encabezado está vacía). Solo se prueba
// la unión cuando la etiqueta NO centra en su propia celda (la
// propia celda manda: «NÚMERO» ya centra y su vecina derecha
// también está vacía, pero no debe descentrarse).
if let Some(enc) = encabezado.as_mut() {
    let mut cols: Vec<(f32, f32)> = Vec::new();
    let mut col = 0usize;
    for celda in enc.iter() {
        let span = celda.grid_span.max(1) as usize;
        let cx0 = bordes.get(col).copied().unwrap_or(0.0);
        let cx1 = bordes
            .get(col + span)
            .copied()
            .unwrap_or(*bordes.last().unwrap_or(&0.0));
        cols.push((cx0, cx1));
        col += span;
    }
    let tiene_texto: Vec<bool> = enc
        .iter()
        .map(|c| c.lineas_x.iter().any(|(lx0, lx1)| lx1 > lx0))
        .collect();
    for i in 0..enc.len() {
        if enc[i].centrado || !tiene_texto[i] {
            continue;
        }
        let mut ux0 = cols[i].0;
        let mut ux1 = cols[i].1;
        let mut j = i;
        while j > 0 && !tiene_texto[j - 1] {
            j -= 1;
            ux0 = cols[j].0;
        }
        let mut k = i;
        while k + 1 < enc.len() && !tiene_texto[k + 1] {
            k += 1;
            ux1 = cols[k].1;
        }
        if ux0 == cols[i].0 && ux1 == cols[i].1 {
            continue; // sin vecinas vacías: ya se midió en su celda
        }
        let mut con = 0usize;
        let mut centradas = 0usize;
        for (lx0, lx1) in &enc[i].lineas_x {
            if *lx1 <= *lx0 {
                continue;
            }
            con += 1;
            let margen_izq = lx0 - ux0;
            let margen_der = ux1 - lx1;
            if (margen_izq - margen_der).abs() <= 6.0 && margen_izq > 3.0 {
                centradas += 1;
            }
        }
        if con > 0 && centradas == con {
            enc[i].centrado = true;
        }
    }
}
for (r, fila) in filas.iter_mut().enumerate() {
    let idx_rango = if tiene_encabezado { r + 1 } else { r };
    let rango_fila = rangos_fila.get(idx_rango).copied().unwrap_or((0.0, 0.0));
    let rango = extension_texto_fila(fila).unwrap_or(rango_fila);
    let mut col = 0usize;
    let mut candidatos: Vec<Option<String>> = Vec::new();
    for celda in fila.iter_mut() {
        candidatos.push(asignar(celda, col, rango));
        col += celda.grid_span.max(1) as usize;
    }
    heredar_sombreado_vacias(fila, &candidatos);
}
// Alineación por columna (v0.11): una columna de números alineados
// a la derecha tiene el mismo borde derecho en todas sus filas
// aunque los inicios varíen; una columna centrada, el mismo centro.
// Se mide solo sobre las filas de datos: el encabezado tiene su
// propia alineación (a menudo centrado o a la izquierda) y su borde
// derecho no es el de la columna, así que contaminaría la medida.
// Solo se consideran celdas de una columna: una celda fusionada no
// dice nada de la alineación de su columna. Hacen falta al menos 2
// líneas: una sola no establece alineación.
let mut por_columna: Vec<Vec<(f32, f32)>> = vec![Vec::new(); usadas.len()];
let mut recoger = |fila: &[Celda]| {
    let mut col = 0usize;
    for celda in fila {
        if celda.grid_span <= 1 {
            for (lx0, lx1) in &celda.lineas_x {
                if *lx1 > *lx0 {
                    por_columna[col].push((*lx0, *lx1));
                }
            }
        }
        col += celda.grid_span.max(1) as usize;
    }
};
for fila in filas.iter() {
    recoger(fila);
}
let mut alineacion_col: Vec<AlineacionCelda> =
    vec![AlineacionCelda::Izquierda; usadas.len()];
// (v0.45, WC) Columna definitivamente a la izquierda: todos los
// inicios iguales (≤6 pt) pero los centros varían (>6 pt, los
// anchos varían). Si inicios Y centros son iguales (todas las
// líneas idénticas, p. ej. los números de 5 cifras de una sola
// página), la medida es ambigua: no dice si la columna es de
// izquierda o centrada, y el centrado por celda se conserva.
let mut def_izq: Vec<bool> = vec![false; usadas.len()];
for (ci, lineas) in por_columna.iter().enumerate() {
    if lineas.len() < 2 {
        continue;
    }
    let (mut min_ini, mut max_ini) = (f32::MAX, f32::MIN);
    let (mut min_fin, mut max_fin) = (f32::MAX, f32::MIN);
    let (mut min_cen, mut max_cen) = (f32::MAX, f32::MIN);
    for (x0, x1) in lineas {
        min_ini = min_ini.min(*x0);
        max_ini = max_ini.max(*x0);
        min_fin = min_fin.min(*x1);
        max_fin = max_fin.max(*x1);
        let c = (x0 + x1) / 2.0;
        min_cen = min_cen.min(c);
        max_cen = max_cen.max(c);
    }
    // Tolerancia 6 pt (la misma de la fusión por borde derecho):
    // los anchos medidos varían unos puntos por los hombros de los
    // glifos (p. ej. "1000" termina 5.8 pt antes que "150").
    if max_fin - min_fin <= 6.0 && max_ini - min_ini > 6.0 {
        alineacion_col[ci] = AlineacionCelda::Derecha;
    } else if max_cen - min_cen <= 6.0 && max_ini - min_ini > 6.0 {
        alineacion_col[ci] = AlineacionCelda::Centro;
    }
    if max_ini - min_ini <= 6.0 && max_cen - min_cen > 6.0 {
        def_izq[ci] = true;
    }
}
// La alineación por columna se escribe solo en las filas de datos:
// el encabezado conserva su alineación propia (centrado o izquierda).
// (v0.45, WC) Cuando la columna se midió como centrada o como
// derecha, o definitivamente a la izquierda, la medida de la
// columna manda sobre el centrado por celda: el centrado por
// celda se mide contra la celda y una celda de nombre de una
// columna (~172 pt) dentro de una columna de 184 pt sale
// simétrica por casualidad y se centra, aunque la columna sea de
// izquierda (el padrón: los nombres de una columna salían
// centrados y los de span a la izquierda). Si la medida es
// ambigua (todas las líneas idénticas) o la columna no se midió,
// el centrado por celda se conserva (los números de 5 cifras de
// una sola página son idénticos: no dicen si la columna centra).
let escribir_alineacion = |fila: &mut [Celda]| {
    let mut col = 0usize;
    for celda in fila.iter_mut() {
        if celda.grid_span <= 1 {
            // (v0.49, W2) La celda de pie no toma la alineación
            // de su columna: su texto se mide contra la forma de
            // fondo que lo cubre, no contra la columna (ver
            // `asignar`): queda a la izquierda, sin centrar.
            if celda.es_pie {
                celda.alineacion = AlineacionCelda::Izquierda;
                celda.centrado = false;
            } else {
                celda.alineacion = alineacion_col[col];
                if alineacion_col[col] == AlineacionCelda::Centro {
                    celda.centrado = true;
                } else if alineacion_col[col] == AlineacionCelda::Derecha || def_izq[col] {
                    celda.centrado = false;
                }
            }
        }
        col += celda.grid_span.max(1) as usize;
    }
};
for fila in filas.iter_mut() {
    escribir_alineacion(fila);
}

let mut anchos: Vec<f32> = Vec::new();
for w in bordes.windows(2) {
    anchos.push((w[1] - w[0]).max(12.0));
}
    (bordes, anchos)
}

/// (v0.97, R152) Cierre de la tabla: rejilla real por orientación,
/// bordes dominantes medidos, fila de título combinada, medidas por
/// fila y bloque final. Extraído verbatim de `region_a_tabla`.
#[allow(clippy::too_many_arguments)]
fn cerrar_tabla_region(
    region: &[Linea],
    config: &Config,
    reglas: &[crate::pdf_entrada::ReglaHorizontal],
    reglas_v: &[crate::pdf_entrada::ReglaVertical],
    titulo_candidato: Option<Linea>,
    usadas: &[f32],
    xs_borde_unicos: &[f32],
    limites_unicos: &[f32],
    y_primera: f32,
    y_ultima: f32,
    encabezado: Option<Vec<Celda>>,
    filas: Vec<Vec<Celda>>,
    filas_lineas: &[Vec<&Linea>],
    bordes: &[f32],
    anchos: Vec<f32>,
) -> DestinoRegion {
// Bordes: rejilla real solo si el PDF dibujó bordes horizontales
// en al menos dos niveles (cada nivel ya cubre ≥40% del ancho)
// Y bordes verticales que cubran al menos la mitad de la altura
// de la tabla en al menos dos bordes de columna. Antes bastaba
// cualquier línea dibujada en la zona para que TODA la tabla
// llevara rejilla, y las tablas detectadas por alineación en las
// diapositivas (una línea suelta de un diagrama, dos subrayados)
// salían con cajitas grises inventadas. Sin rejilla dibujada, la
// tabla sale sin bordes (como las firmas).
let alto_tabla = (y_ultima - y_primera).max(1.0);
let mut bordes_v_reales = 0usize;
for &bx in xs_borde_unicos {
    // Unión de los segmentos verticales cerca de bx, recortados
    // a la altura de la tabla (los bordes se dibujan celda a
    // celda: ningún segmento solo cubre la tabla, pero juntos sí).
    let mut segs: Vec<(f32, f32)> = reglas_v
        .iter()
        .filter(|r| (r.x - bx).abs() <= 3.0)
        .map(|r| (r.y0.max(y_primera), r.y1.min(y_ultima)))
        .filter(|(a, b)| b > a)
        .collect();
    segs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut cubierto = 0.0f32;
    let mut cur0 = f32::NEG_INFINITY;
    let mut cur1 = f32::NEG_INFINITY;
    for (a, b) in segs {
        if a <= cur1 {
            cur1 = cur1.max(b);
        } else {
            if cur1 > cur0 {
                cubierto += cur1 - cur0;
            }
            cur0 = a;
            cur1 = b;
        }
    }
    if cur1 > cur0 {
        cubierto += cur1 - cur0;
    }
    if cubierto / alto_tabla >= 0.5 {
        bordes_v_reales += 1;
    }
}
// (v0.92, R141) Rejilla por orientación: horizontales en al
// menos dos niveles o verticales reales en al menos dos
// bordes. Antes se exigían las dos orientaciones y una tabla
// booktabs (solo horizontales) salía sin ningún borde; ahora
// cada orientación dibujada sale con su borde medido y la no
// dibujada sale none. Las guardas de arriba (niveles que cubren
// el 40%, verticales que cubren la mitad) siguen evitando la
// rejilla inventada en tablas por alineación.
let rejilla_h = limites_unicos.len() >= 2;
let rejilla_v = bordes_v_reales >= 2;
let con_bordes = rejilla_h || rejilla_v;
// Borde dominante medido por orientación (color y grosor de las
// reglas dibujadas dentro de la tabla, ponderado por longitud):
// la rejilla negra de 1 pt sale negra de 1 pt, no gris BFBFBF.
let dominante = |muestras: Vec<((u8, u8, u8), f32, f32)>| -> Option<BordeMedido> {
    let mut grupos: Vec<((u8, u8, u8), i32, f32)> = Vec::new();
    for (color, grosor, peso) in muestras {
        if grosor <= 0.0 || peso <= 0.0 {
            continue;
        }
        let clave = (grosor * 4.0).round() as i32;
        match grupos.iter_mut().find(|(c, g, _)| *c == color && *g == clave) {
            Some((_, _, total)) => *total += peso,
            None => grupos.push((color, clave, peso)),
        }
    }
    grupos
        .into_iter()
        .max_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(color, clave, _)| BordeMedido {
            color,
            grosor_pt: clave as f32 / 4.0,
        })
};
let (bx0, bx1) = (
    bordes.first().copied().unwrap_or(0.0),
    bordes.last().copied().unwrap_or(0.0),
);
let dominante_h = dominante(
    reglas
        .iter()
        .filter(|r| r.y >= y_primera - 20.0 && r.y <= y_ultima + 20.0)
        .filter_map(|r| {
            let peso = r.x1.min(bx1) - r.x0.max(bx0);
            match r.color {
                Some(color) if peso > 0.0 => Some((color, r.grosor_pt, peso)),
                _ => None,
            }
        })
        .collect(),
);
let dominante_v = dominante(
    reglas_v
        .iter()
        .filter(|r| r.x >= bx0 - 3.0 && r.x <= bx1 + 3.0)
        .filter_map(|r| {
            let peso = r.y1.min(y_ultima + 20.0) - r.y0.max(y_primera - 20.0);
            match r.color {
                Some(color) if peso > 0.0 => Some((color, r.grosor_pt, peso)),
                _ => None,
            }
        })
        .collect(),
);
let bordes_medidos = if dominante_h.is_none() && dominante_v.is_none() {
    None
} else {
    Some(BordesMedidos {
        // Orientación con rejilla pero sin color medido (aristas
        // de rectángulos de fondo): hereda el medido de la otra.
        // Orientación sin rejilla: None (sale sin borde).
        horizontal: if rejilla_h {
            dominante_h.or(dominante_v)
        } else {
            None
        },
        vertical: if rejilla_v {
            dominante_v.or(dominante_h)
        } else {
            None
        },
    })
};

// Fila de título combinada: la línea candidata es el título de la
// tabla si va justo antes de su primera fila (hueco de al menos 8
// pt y como mucho 1.6× el paso de fila) y es claramente mayor que
// el encabezado (1.3× su tamaño). En el simposio, "Conferencias
// magistrales del Simposio" (14 pt) va 23.8 pt antes del
// encabezado (8 pt) con paso de fila ~19.5 pt: se acepta. En
// cambio, "Duración: 45 minutos…" (8 pt) antes de la tabla de
// "Mesa de trabajo" no es mayor que su encabezado y se rechaza.
let titulo = match titulo_candidato {
    Some(cand) => {
        let primera_y = filas_lineas[0][0].y;
        let tam_primera = filas_lineas[0][0].tamano.max(6.0);
        let mut huecos: Vec<f32> = filas_lineas
            .windows(2)
            .map(|w| w[1][0].y - w[0][0].y)
            .filter(|h| *h > 0.0)
            .collect();
        huecos.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let paso_fila = huecos
            .get(huecos.len() / 2)
            .copied()
            .unwrap_or(tam_primera * 2.0);
        let hueco_titulo = primera_y - cand.y;
        // (v0.61, R16) Frontera de tabla: si una regla horizontal
        // separa al candidato de la primera fila, el candidato
        // está FUERA del borde de la tabla — es su título (un
        // encabezado del documento), no una fila. El borde
        // superior dibujado es la frontera: el título de «Pares
        // de apriete» (oficio-1) y el de «Producción semanal»
        // (oficio-3) quedan como párrafos Heading antes de la
        // tabla en vez de tragarse como fila 0. Sin regla entre
        // ambos, se mantiene el comportamiento anterior.
        let fuera_por_regla = limites_unicos
            .iter()
            .any(|y| *y > cand.y && *y < primera_y);
        if hueco_titulo >= 8.0
            && hueco_titulo <= 1.6 * paso_fila
            && cand.tamano >= 1.3 * tam_primera
            && !fuera_por_regla
        {
            let x0 = cand
                .fragmentos
                .iter()
                .map(|f| f.x)
                .fold(f32::INFINITY, f32::min);
            let x1 = cand
                .fragmentos
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max);
            let mut celda = Celda::vacia();
            celda.lineas = vec![cand.corridas(config)];
            celda.lineas_x = vec![(x0, x1)];
            celda.lineas_y = vec![cand.y];
            celda.fin_x = x1;
            celda.grid_span = usadas.len() as u32;
            celda.sin_bordes = true;
            Some(vec![celda])
        } else {
            None
        }
    }
    None => None,
};

// Medidas por fila para el relleno vertical medido (post-pase):
// y de la primera baseline, nº de baselines distintas (renglones
// de la celda más alta) y tamaño máximo de la fila. El paso entre
// dos primeras baselines seguidas es la altura de la fila.
let mut medidas_fila: Vec<(f32, u32, f32)> = Vec::new();
for fila in filas_lineas {
    if fila.is_empty() {
        continue;
    }
    let y_primera = fila.iter().map(|l| l.y).fold(f32::INFINITY, f32::min);
    let mut ys: Vec<f32> = fila.iter().map(|l| l.y).collect();
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut n = 0u32;
    let mut ultima: Option<f32> = None;
    for y in ys {
        if ultima.map(|u| (y - u).abs() > 1.0).unwrap_or(true) {
            n += 1;
            ultima = Some(y);
        }
    }
    let tam_max = fila
        .iter()
        .map(|l| l.tamano)
        .fold(0.0f32, f32::max)
        .max(6.0);
    medidas_fila.push((y_primera, n.max(1), tam_max));
}

depurar_region(
    &format!(
        "tabla:filas={} encabezado={} con_bordes={}",
        filas.len(),
        encabezado.is_some(),
        con_bordes
    ),
    region,
);
DestinoRegion::Tabla(Bloque::Tabla {
    anchos_pt: anchos,
    encabezado,
    filas,
    con_bordes,
    bordes_medidos,
    titulo,
    medidas_fila,
    // El relleno se calcula en el post-pase de `reconstruir`, cuando
    // ya se conoce el interlineado global de las celdas.
    relleno_vertical_pt: 0.0,
    // Borde izquierdo medido (v0.41): el primer borde de columna;
    // el comparador lo usa para la sangría de tabla (tblInd).
    x_pt: bordes.first().copied(),
    sangria_pt: 0.0,
})
}

pub(crate) fn region_a_tabla(
    region: &[Linea],
    columnas: &[f32],
    ancho_pagina: f32,
    reglas: &[crate::pdf_entrada::ReglaHorizontal],
    reglas_v: &[crate::pdf_entrada::ReglaVertical],
    rellenos: &[crate::pdf_entrada::Relleno],
    degradados: &[crate::pdf_entrada::Degradado],
    titulo_candidato: Option<Linea>,
    muestras_interlineado: &mut Vec<(f32, f32)>,
    bandas: &[(f32, f32)],
    config: &Config,
) -> DestinoRegion {
    // (v0.50, W1b) Los fragmentos recuperados por OCR no participan
    // en la detección de tablas: el OCR recupera texto lineal sin
    // estructura tabular, y agrupar sus fragmentos inventa tablas que
    // el PDF no tiene (el pie de la p. 230 de Cosmos salía como tabla
    // 1x4 con basura OCR). Se retiran los fragmentos OCR de cada
    // línea y se descartan las líneas que quedan vacías; el resto de
    // la detección trabaja solo con texto nativo del PDF. Las líneas
    // OCR siguen su camino normal a párrafos fuera de aquí.
    let sin_ocr: Vec<Linea> = region
        .iter()
        .filter_map(|l| {
            let mut copia = l.clone();
            copia.fragmentos.retain(|f| !f.de_ocr);
            if copia.fragmentos.is_empty() {
                None
            } else {
                copia.x = copia
                    .fragmentos
                    .iter()
                    .map(|f| f.x)
                    .fold(f32::INFINITY, f32::min);
                Some(copia)
            }
        })
        .collect();
    let region: &[Linea] = &sin_ocr;
    if region.len() < 2 || columnas.len() < 2 {
        depurar_region("ninguna:pocas-lineas-o-columnas", region);
        return DestinoRegion::Ninguna;
    }
    // Sub-líneas por línea base fina (ver sublineas_de_linea).
    let sublineas: Vec<Linea> = region
        .iter()
        .flat_map(|l| sublineas_de_linea(l, config))
        .collect();
    let region: &[Linea] = &sublineas;
    // Bloque de dos columnas (firmas) antes que la tabla normal.
    if let Some(tabla) = bloque_dos_columnas(region, ancho_pagina, config, reglas) {
        depurar_region("tabla:dos-columnas", region);
        return DestinoRegion::Tabla(tabla);
    }
    // (v0.97, R152) Racimos de columnas y sus fusiones.
    let Some((usadas, soporte, inicios, fines)) =
        columnas_usadas_region(region, config)
    else {
        return DestinoRegion::Ninguna;
    };
    // (v0.47, WD, temporal) Columnas finales de la región, con
    // soporte e intervalo de texto, para diagnosticar columnas
    // fantasma (encabezados y renglones envueltos desplazados).
    if std::env::var_os("NWISH_DEBUG_TABLA").is_some() {
        let primera = region
            .first()
            .map(|l| {
                l.fragmentos
                    .iter()
                    .map(|f| f.texto.as_str())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default();
        eprintln!(
            "[tabla] usadas={:?} soporte={:?} inicios={:?} fines={:?} primera={:?}",
            usadas
                .iter()
                .map(|c| (c * 10.0).round() / 10.0)
                .collect::<Vec<_>>(),
            soporte,
            inicios
                .iter()
                .map(|c| (c * 10.0).round() / 10.0)
                .collect::<Vec<_>>(),
            fines
                .iter()
                .map(|c| (c * 10.0).round() / 10.0)
                .collect::<Vec<_>>(),
            primera.chars().take(40).collect::<String>()
        );
    }

    // Texto corrido a dos columnas, no una tabla (v0.20): las líneas de
    // cada columna salen como párrafos en orden de lectura. Sin guarda
    // de diseño (v0.22): en este libro las reglas verticales a toda la
    // altura son los bordes de las fotos y las bandas de diseño, no
    // bordes de tabla, y un relleno lateral solapa el rectángulo de
    // cualquier región de texto de la página — contarlas como tabla
    // bloqueaba 50 regiones que ya convertían bien. El test de
    // continuación de frase protege solo a las tablas reales.
    if let Some(cols) = texto_en_columnas(region, &usadas, &soporte, bandas, config) {
        depurar_region(
            &format!("columnas:n={}", cols.len()),
            region,
        );
        return DestinoRegion::Columnas(cols);
    }
    depurar_region("columnas:rechazada", region);
    // (v0.61, R18) Lista de referencias: el texto corrido en
    // columnas no pasa el test de continuación de frase (las
    // continuaciones empiezan por nombre propio o «[n]»), así que
    // texto_en_columnas la rechaza y caería a tabla. Una lista de
    // referencias es texto corrido en columnas: se parte por columna
    // y cada entrada sale como párrafo (la sangría francesa la pone
    // el camino de párrafos).
    if es_lista_referencias(region, config) {
        if let Some(cols) = columnas_referencias(region, config) {
            depurar_region(
                &format!("columnas:referencias:n={}", cols.len()),
                region,
            );
            return DestinoRegion::Columnas(cols);
        }
    }
    // (v0.70, R54) Bloque centrado sin rejilla (autores/afiliaciones):
    // párrafos centrados, no tabla dispersa.
    if es_bloque_centrado_sin_rejilla(
        region,
        &usadas,
        &soporte,
        ancho_pagina,
        reglas,
        reglas_v,
        config,
    ) {
        depurar_region("ninguna:bloque-centrado", region);
        return DestinoRegion::Ninguna;
    }

    // (v0.97, R152) Rejilla dibujada y columnas exteriores vacías.
    let RejillaRegion {
        usadas,
        soporte: _soporte,
        inicios,
        fines,
        xs_borde_unicos,
        bordes_rejilla,
        vacia_izq,
        vacia_der,
        x0_tabla,
        x1_tabla,
        y_primera,
        y_ultima,
    } = rejilla_dibujada_region(
        region, reglas, reglas_v, config, usadas, soporte, inicios, fines,
    );
    // (v0.97, R152) Filas y celdas de la región.
    let Some(FilasRegion {
        limites_unicos,
        limites_col,
        mut encabezado,
        encabezado_y,
        mut filas,
        filas_y,
        filas_lineas,
        rangos_fila,
        tiene_encabezado,
    }) = filas_y_celdas_region(
        region,
        reglas,
        config,
        &usadas,
        &inicios,
        &fines,
        vacia_izq,
        vacia_der,
        &bordes_rejilla,
        x0_tabla,
        x1_tabla,
        y_primera,
        y_ultima,
        muestras_interlineado,
    )
    else {
        return DestinoRegion::Ninguna;
    };

    // (v0.97, R152) Texto duplicado y celdas combinadas.
    let Some((min_inicio, max_fin)) = combinadas_region(
        region,
        reglas,
        reglas_v,
        config,
        &usadas,
        &limites_col,
        &xs_borde_unicos,
        &bordes_rejilla,
        &mut encabezado,
        encabezado_y,
        &mut filas,
        &filas_y,
    ) else {
        return DestinoRegion::Ninguna;
    };

    // (v0.97, R152) Anchos, sombreado y alineación.
    let (bordes, anchos) = anchos_sombreado_alineacion_region(
        reglas_v,
        rellenos,
        degradados,
        ancho_pagina,
        config,
        &usadas,
        x1_tabla,
        y_primera,
        y_ultima,
        &bordes_rejilla,
        &xs_borde_unicos,
        &min_inicio,
        &max_fin,
        &mut encabezado,
        &mut filas,
        tiene_encabezado,
        &rangos_fila,
    );

    // (v0.97, R152) Cierre de la tabla.
    cerrar_tabla_region(
        region,
        config,
        reglas,
        reglas_v,
        titulo_candidato,
        &usadas,
        &xs_borde_unicos,
        &limites_unicos,
        y_primera,
        y_ultima,
        encabezado,
        filas,
        &filas_lineas,
        &bordes,
        anchos,
    )
}

// ---- movido desde src/reconstruccion.rs (v0.41, punto 5) ----
/// Base más baja del texto del cuerpo de una página (sin folios):
/// la usa R2 (mobiliario del pie) para saber qué queda por debajo del
/// cuerpo. Misma regla que la de los márgenes (v0.31).
pub(crate) fn y_cuerpo_max_pagina(pagina: &crate::pdf_entrada::PaginaExtraida) -> f32 {
    pagina
        .fragmentos
        .iter()
        .enumerate()
        .filter(|(fi, f)| {
            !f.texto.trim().is_empty()
                && !(pagina.rotacion == 0 && f.angulo.abs() > 1.0)
                && !es_folio_pagina(&pagina.fragmentos, *fi)
        })
        .map(|(_, f)| f.y + 0.25 * f.tamano)
        .fold(0.0f32, f32::max)
}

pub(crate) fn bloque_dibujo(
    dib: &crate::pdf_entrada::DibujoVectorial,
    diapositiva: bool,
    // (v0.33) ¿Tiene fondo esta página? Un rectángulo blanco es
    // invisible sobre página blanca, pero se ve sobre fondo de color.
    // Antes se miraba doc.fondos (todo el documento): en cuanto una
    // página tenía fondo (p. ej. la portada partida en paneles), el
    // descarte dejaba de dispararse en TODAS las páginas y ~320
    // rectángulos blancos del cuerpo salían como formas (el libro
    // pasaba de 318 a 389 páginas en LO). La página manda, no el
    // documento.
    pagina_con_fondo: bool,
    // (v0.33) Imágenes de esta página (coordenadas de página): un
    // rectángulo blanco que coincide con una imagen es su respaldo
    // (el PDF dibuja primero el rectángulo y la foto encima). En el
    // .docx la foto va al encabezado (detrás de todo) y el rectángulo
    // quedaría como forma anclada DELANTE, tapando la foto y el texto
    // que va encima (la portada del Cosmos salía blanca en LO con el
    // texto recortado al borde izquierdo). Coincidir ±2 pt basta.
    imagenes: &[crate::pdf_entrada::ImagenExtraida],
    // (v0.35) Ancho efectivo de la página: detecta la banda de
    // página (rectángulo de color a sangre en la parte superior).
    ancho_pagina_pt: f32,
    // (v0.40) Borde superior de la zona visible de la página
    // (CropBox; 0 sin CropBox): la banda recortada arranca ahí, no
    // en y=0, y solo queda su franja visible.
    y_visible_sup_pt: f32,
    // (v0.39, ítem 5) Fragmentos de texto de la página y base más baja
    // del cuerpo: R1 (marco de grupo de figuras) exige que no haya
    // texto dentro del marco; R2 (mobiliario del pie) exige que el
    // recto quede por debajo del cuerpo.
    fragmentos: &[crate::pdf_entrada::Fragmento],
    y_cuerpo_max: f32,
    doc: &mut DocumentoSalida,
    reporte: &mut ReporteReconstruccion,
    config: &Config,
) -> Option<Bloque> {
    match dib.forma {
        Some(forma) => {
            // (v0.41, punto 2; v0.42, punto 4) Geometría como se
            // pintó: las decisiones de consumo de abajo comparan el
            // dibujo con las imágenes y los fragmentos. Los dibujos
            // guardan su caja pintada en `rect_original` y las
            // imágenes la suya (ver `rect_pintado_imagen`): con la
            // caja recortada, un marco que cruza el borde del
            // CropBox dejaba de contener o de coincidir con su foto
            // y resucitaba como marco vacío (v0.40: 177→263; el
            // recorte del ráster de v0.42 lo reintrodujo: 132→146).
            // La EMISIÓN sigue con la caja recortada
            // (x_pt/y_pt/ancho_pt/alto_pt de abajo): solo cambia qué
            // se descarta, no lo que se dibuja.
            let (px0, py0, px1, py1) = rect_pintado_dibujo(dib);
            let (p_ancho, p_alto) = (px1 - px0, py1 - py0);
            // Rectángulo blanco (v0.21): invisible sobre la página
            // blanca y en el flujo solo ocupa alto (la portada del
            // Cosmos trae uno de 280×281 pt que empujaba el contenido
            // a la página 2). Se descarta si no es diapositiva (en
            // diapositiva va anclado y no ocupa alto) y la página no
            // tiene fondo de color (sobre fondo sí se vería), sin
            // trazo visible. Y se descarta SIEMPRE si coincide con
            // una imagen de la página: es su respaldo y la imagen lo
            // cubre entero en el PDF; conservarlo lo pondría delante
            // de la foto y del texto (v0.33, portada del Cosmos).
            // (v0.42, punto 4) La coincidencia se mide con la caja
            // como se pintó de la imagen, no con la visible.
            let es_respaldo_imagen = imagenes.iter().any(|img| {
                let (ix0, iy0, ix1, iy1) = rect_pintado_imagen(img);
                (px0 - ix0).abs() <= 2.0
                    && (py0 - iy0).abs() <= 2.0
                    && (p_ancho - (ix1 - ix0)).abs() <= 2.0
                    && (p_alto - (iy1 - iy0)).abs() <= 2.0
            });
            // (v0.38) Marco o respaldo de una imagen, de cualquier
            // color y con o sin trazo: un rectángulo cuya caja
            // CONTIENE la de una imagen de la página (misma x, y y
            // ancho; alto igual o un poco mayor: el marco del Big
            // Rip mide 339×297 pt y su foto 339×284) y no es mucho
            // mayor que ella (área ≤ 1.5×) es el respaldo o el marco
            // de esa imagen, no contenido propio. La foto ya muestra
            // esa zona; emitir el rectángulo aparte lo deja como una
            // losa sólida (si va relleno, como el rectángulo oscuro
            // de 149×115 pt de la p191 del Cosmos) o como un marco
            // vacío enorme (si solo lleva trazo, como el marco del
            // Big Rip), en otra página y lejos de su foto. Se
            // descarta: la foto es el contenido. La banda de página
            // y los paneles grandes no caen aquí (su área es mucho
            // mayor que la de cualquier foto).
            // (v0.42, punto 4) La contención se mide con la caja
            // como se pintó de la imagen, no con la visible.
            let es_marco_imagen = imagenes.iter().any(|img| {
                let (ix0, iy0, ix1, iy1) = rect_pintado_imagen(img);
                px0 <= ix0 + 2.0
                    && py0 <= iy0 + 2.0
                    && px1 >= ix1 - 2.0
                    && py1 >= iy1 - 2.0
                    && p_ancho * p_alto <= 1.5 * (ix1 - ix0) * (iy1 - iy0)
            });
            if forma == crate::pdf_entrada::FormaNativa::Rectangulo
                && es_marco_imagen
            {
                reporte.formas_blancas_descartadas += 1;
                return None;
            }
            // (v0.39) Marco de grupo de figuras (R1, ítem 5): rectángulo
            // con trazo, sin relleno (o blanco), sin texto dentro, que
            // encierra ≥1 foto y mucho mayor que ellas (área > 1.5× la
            // unión de sus cajas). Generaliza es_marco_imagen (una foto,
            // área ≤1.5×): el marco azul de un grupo de 2 fotos (Cosmos
            // p23: 508×442, área 5.4× la de las fotos) es un filete, no
            // contenido; las fotos quedan intactas y solo se pierde el
            // filete. Un marco con texto dentro se conserva (puede ser
            // un cuadro) y uno sin foto también (K3).
            let es_marco_grupo = forma == crate::pdf_entrada::FormaNativa::Rectangulo
                && dib.con_trazo
                && matches!(dib.color_relleno, None | Some((255, 255, 255)))
                && {
                    let (x0, y0) = (px0, py0);
                    let (x1, y1) = (px1, py1);
                    // Fotos contenidas (centro dentro) y su unión.
                    // (v0.42, punto 4) Con la caja como se pintó de
                    // cada foto: su centro visible se desplaza al
                    // recortar el ráster y la unión visible encoge,
                    // y el marco dejaría de reconocerse como grupo.
                    let mut n = 0usize;
                    let (mut ux0, mut uy0) = (f32::INFINITY, f32::INFINITY);
                    let (mut ux1, mut uy1) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
                    let mut contenidas: Vec<(f32, f32, f32, f32)> = Vec::new();
                    for img in imagenes {
                        let (ix0, iy0, ix1, iy1) = rect_pintado_imagen(img);
                        let cx = (ix0 + ix1) / 2.0;
                        let cy = (iy0 + iy1) / 2.0;
                        if cx >= x0 && cx <= x1 && cy >= y0 && cy <= y1 {
                            n += 1;
                            contenidas.push((ix0, iy0, ix1, iy1));
                            ux0 = ux0.min(ix0);
                            uy0 = uy0.min(iy0);
                            ux1 = ux1.max(ix1);
                            uy1 = uy1.max(iy1);
                        }
                    }
                    // ¿Hay texto dentro del marco que NO esté sobre una
                    // foto? (v0.39) El rótulo que va impreso SOBRE la
                    // foto (ejes, cifras, etiquetas de la imagen) no
                    // es contenido del marco: sin excluirlo, el marco
                    // de la Figura 4.1 (p25) no se descartaba por el
                    // «12 34» de su foto. El texto del panel (los datos
                    // del Sol en p23) sí bloquea el descarte.
                    let texto_dentro = fragmentos.iter().any(|f| {
                        if f.texto.trim().is_empty() {
                            return false;
                        }
                        let cx = f.x + f.ancho / 2.0;
                        let cy = f.y - f.tamano / 2.0;
                        if !(cx >= x0 && cx <= x1 && cy >= y0 && cy <= y1) {
                            return false;
                        }
                        !contenidas.iter().any(|(ix0, iy0, ix1, iy1)| {
                            cx >= *ix0 - 1.0
                                && cx <= *ix1 + 1.0
                                && cy >= *iy0 - 1.0
                                && cy <= *iy1 + 1.0
                        })
                    });
                    !texto_dentro
                        && n >= 1
                        && p_ancho * p_alto
                            > 1.5 * (ux1 - ux0).max(0.0) * (uy1 - uy0).max(0.0)
                };
            if es_marco_grupo {
                reporte.formas_blancas_descartadas += 1;
                return None;
            }
            // (v0.39) Mobiliario del pie (R2, ítem 5): rectángulo
            // relleno, sin trazo, pequeño (≤50×10 pt) y por debajo del
            // cuerpo (su y supera la base más baja del texto). Es la
            // regla gris del folio (44×7 pt, 212 en el Cosmos): el
            // folio numérico ya vive en el pie como campo PAGE; solo
            // se pierde el tick gris.
            if forma == crate::pdf_entrada::FormaNativa::Rectangulo
                && !dib.con_trazo
                && dib.color_relleno.is_some()
                && p_ancho <= 50.0
                && p_alto <= 10.0
                && py0 > y_cuerpo_max
            {
                reporte.formas_blancas_descartadas += 1;
                return None;
            }
            if forma == crate::pdf_entrada::FormaNativa::Rectangulo
                && !dib.con_trazo
                && dib.color_relleno == Some((255, 255, 255))
                && ((!diapositiva && !pagina_con_fondo) || es_respaldo_imagen)
            {
                reporte.formas_blancas_descartadas += 1;
                return None;
            }
            reporte.formas_nativas += 1;
            match forma {
                crate::pdf_entrada::FormaNativa::Linea => reporte.formas_lineas += 1,
                crate::pdf_entrada::FormaNativa::Rectangulo => {
                    reporte.formas_rectangulos += 1
                }
                crate::pdf_entrada::FormaNativa::Triangulo => {
                    reporte.formas_triangulos += 1
                }
                crate::pdf_entrada::FormaNativa::Elipse => reporte.formas_elipses += 1,
                crate::pdf_entrada::FormaNativa::Libre => reporte.formas_libres += 1,
            }
            // Banda de página (v0.35): un rectángulo de color que
            // cubre (casi) todo el ancho de la página y arranca en su
            // parte superior es la banda de un capítulo (o de una
            // portada interior): va anclada a la página, a sangre y
            // detrás del texto, no en línea capada al ancho útil (así
            // salía antes: 423 pt en vez de 612, y empujando el
            // contenido hacia abajo). No en diapositivas: allí todo
            // va anclado ya y la posición absoluta manda.
            // (v0.40) La banda recortada por el CropBox arranca en
            // el borde superior visible (su parte de arriba queda
            // oculta) y solo queda su franja visible, más baja que
            // 40 pt: se acepta desde 15 pt cuando arranca en el
            // borde visible. Sin CropBox (borde 0) vale la regla de
            // siempre (arranca arriba del todo y mide ≥40 pt).
            let alto_min_banda = if y_visible_sup_pt > 0.0 { 15.0 } else { 40.0 };
            let es_banda_pagina = !diapositiva
                && forma == crate::pdf_entrada::FormaNativa::Rectangulo
                && matches!(dib.color_relleno, Some((r, g, b)) if (r, g, b) != (255, 255, 255))
                && dib.x <= 2.0
                && dib.x + dib.ancho_pt >= ancho_pagina_pt - 2.0
                && dib.ancho_pt >= 100.0
                && dib.alto_pt >= alto_min_banda
                && dib.y <= y_visible_sup_pt + 10.0;
            if es_banda_pagina {
                reporte.bandas_pagina += 1;
            }
            // (v0.42, punto 8) Banda de página: se emite con el
            // rectángulo como se pintó (rect_original), no con la
            // caja recortada por el CropBox. El recorte solo oculta
            // parte de la banda al visor, pero en el Word la banda
            // es el fondo del título y del autor, que viven por
            // encima del borde visible (en el Cosmos la banda mide
            // ~207 pt pintada y el recorte la dejaba en ~21 pt: una
            // franja fina en vez de la banda). La posición y el
            // tamaño declarados de la forma son los pintados; el
            // resto de dibujos sigue con su caja recortada.
            let (bx0, by0, bx1, by1) = if es_banda_pagina {
                rect_pintado_dibujo(dib)
            } else {
                (
                    dib.x,
                    dib.y,
                    dib.x + dib.ancho_pt,
                    dib.y + dib.alto_pt,
                )
            };
            // (v0.43, punto 6) Tarjeta con texto encima: el
            // rectángulo va DETRÁS del texto, no delante. En
            // diapositiva todo va anclado y sin esto la tarjeta
            // tapaba el título (la caja blanca del título de la
            // portada). Solo cuando hay texto dentro: un rectángulo
            // vacío no es una tarjeta. (v0.43, punto 6d) Vale para
            // cualquier color de relleno, no solo blanco: una banda
            // negra con texto blanco encima (la banda del código de
            // barras) es la misma tarjeta — el texto se lee SOBRE
            // ella — y delante taparía el texto.
            let es_tarjeta_blanca = forma == crate::pdf_entrada::FormaNativa::Rectangulo
                && !dib.con_trazo
                && dib.color_relleno.is_some()
                && fragmentos.iter().any(|f| {
                    if f.texto.trim().is_empty() {
                        return false;
                    }
                    let cx = f.x + f.ancho / 2.0;
                    let cy = f.y - f.tamano / 2.0;
                    cx >= px0 && cx <= px1 && cy >= py0 && cy <= py1
                });
            // (v0.43, punto D) Forma en zona de membrete o de pie: una
            // forma nativa cuya caja asoma por encima de la primera
            // línea de texto o por debajo de la última es mobiliario
            // de página (sello, logotipo, filete), no contenido del
            // flujo: va anclada en su posición medida. En línea cae
            // al inicio del flujo (arriba a la izquierda) y el texto
            // del membrete se le encima (boleta de primaria: el
            // círculo guinda del logotipo, 32 pt, salía arriba a la
            // izquierda tapando el sello). Margen de 8 pt: una viñeta
            // o un marcador de la primera línea no dispara la regla.
            // Sin texto en la página no se aplica.
            let mut y_texto_sup = f32::INFINITY;
            let mut y_texto_inf = f32::NEG_INFINITY;
            for f in fragmentos {
                if f.texto.trim().is_empty() {
                    continue;
                }
                y_texto_sup = y_texto_sup.min(f.y - f.tamano);
                y_texto_inf = y_texto_inf.max(f.y + 0.25 * f.tamano);
            }
            // (v0.43, punto D) Forma en zona de membrete o de pie: una
            // forma pequeña, sin texto dentro, cuya caja arranca a la
            // altura de la primera línea de texto (o termina a la
            // altura de la última) es mobiliario de página (sello,
            // logotipo), no contenido del flujo: va anclada en su
            // posición medida. En línea cae al inicio del flujo
            // (arriba a la izquierda) y el texto del membrete se le
            // encima (boleta de primaria: el círculo guinda del
            // logotipo, 28 pt, arranca a la altura del título y salía
            // arriba a la izquierda tapando el sello). El tope de
            // 120 pt deja fuera los marcos de figura (anchos) y la
            // condición de no tener texto dentro deja fuera las
            // tarjetas y bandas con rótulo.
            let tiene_texto_dentro = fragmentos.iter().any(|f| {
                if f.texto.trim().is_empty() {
                    return false;
                }
                let cx = f.x + f.ancho / 2.0;
                let cy = f.y - f.tamano / 2.0;
                cx >= px0 && cx <= px1 && cy >= py0 && cy <= py1
            });
            // (v0.66, R44) La forma libre conserva la colocación que
            // tenía como raster (en línea salvo diapositiva): anclarla
            // por fuera_texto mejoraba el árbol pero empujaba el
            // PDF pesado una página; medido en ambos controles.
            let fuera_texto = forma != crate::pdf_entrada::FormaNativa::Libre
                && y_texto_sup.is_finite()
                && !tiene_texto_dentro
                && p_ancho <= 120.0
                && (py0 <= y_texto_sup + 2.0 || py1 > y_texto_inf + 8.0);
            // (v0.46, WA) Fondo de figura/tabla con su tramo medido:
            // un rectángulo alto (>60 pt) que contiene texto o
            // figuras no se emite en línea: en modo fiel se emite
            // anclado a su párrafo portador y detrás de su contenido.
            // (v0.48, W2) Ya NO se recorta a su tramo vertical medido:
            // el recorte existía para que un panel de 475 pt no
            // ocupara 475 pt de flujo como bloque vacío, pero un
            // fondo anclado no ocupa flujo (viaja con su portador
            // detrás del texto); recortarlo aquí perdía su borde
            // inferior medido antes de que recoger lo viera, y la
            // Fig 15.4 quedaba sin su panel (~180 pt de azul bajo
            // la foto). La altura la gobiernan recoger (recorta el
            // fondo al grupo, v0.46) y el anclaje a su pie, que solo
            // devuelve el borde medido cuando la franja bajo el
            // grupo no trae texto (REGLA 2). Un marco de solo trazo
            // conserva su caja (su borde ES el dibujo). Solo
            // rectángulos altos con contenido dentro: una tarjeta
            // ceñida a su texto, una banda y un panel a sangre no
            // se tocan.
            // (v0.60, R11) Panel corto con borde como fondo: el
            // umbral de 60 pt se escribió para paneles altos y deja
            // fuera los paneles cortos de una o dos líneas (el del
            // doc 2 mide 46,0 pt). Un rectángulo ancho con relleno
            // de color (no blanco) y contenido dentro es el fondo
            // de ese texto aunque mida menos de 60 pt de alto.
            // Tramo vertical medido del contenido dentro del
            // rectángulo (texto por su centro, figuras por su
            // centro): arriba = base menos ascendente, abajo =
            // base más descendente. Misma prueba de centro que
            // es_tarjeta_blanca y tiene_texto_dentro.
            let mut sup = f32::INFINITY;
            let mut inf = f32::NEG_INFINITY;
            let mut n_contenido = 0usize;
            for f in fragmentos {
                if f.texto.trim().is_empty() {
                    continue;
                }
                let cx = f.x + f.ancho / 2.0;
                let cy = f.y - f.tamano / 2.0;
                if cx >= px0 && cx <= px1 && cy >= py0 && cy <= py1 {
                    sup = sup.min(f.y - f.tamano);
                    inf = inf.max(f.y + 0.3 * f.tamano);
                    n_contenido += 1;
                }
            }
            for img in imagenes {
                let (ix0, iy0, ix1, iy1) = rect_pintado_imagen(img);
                let cx = (ix0 + ix1) / 2.0;
                let cy = (iy0 + iy1) / 2.0;
                if cx >= px0 && cx <= px1 && cy >= py0 && cy <= py1 {
                    sup = sup.min(iy0);
                    inf = inf.max(iy1);
                    n_contenido += 1;
                }
            }
            let mut anclar_fondo = false;
            let fondo_es_relleno = dib.color_relleno.is_some();
            let panel_corto = matches!(
                dib.color_relleno,
                Some((r, g, b)) if (r, g, b) != (255, 255, 255)
            ) && n_contenido > 0
                && (bx1 - bx0) >= 0.6 * ancho_pagina_pt;
            if forma == crate::pdf_entrada::FormaNativa::Rectangulo
                && config.modo == ModoSalida::Fiel
                && !diapositiva
                && !es_banda_pagina
                && ((by1 - by0) > 60.0 || panel_corto)
                && !(p_ancho >= 0.9 * ancho_pagina_pt && (by1 - by0) > 400.0)
            {
                if n_contenido > 0 && sup.is_finite() {
                    // El fondo viaja con su contenido: su texto y
                    // sus figuras ya viven en el flujo, así que el
                    // rectángulo no necesita reservar altura.
                    anclar_fondo = true;
                }
            }
            let (bx0, by0, bx1, by1) = (bx0, by0, bx1, by1);
            let mut anclado = diapositiva || es_banda_pagina || fuera_texto;
            let mut ancla_parrafo = false;
            // (v0.72, R57) Forma libre descompuesta de un racimo:
            // se ancla como la imagen agrupada que sustituye (a su
            // párrafo portador, en sus coordenadas del PDF, con su
            // altura reservada una sola vez por la racha de
            // hermanas). En línea cada hermana ocuparía la altura
            // entera del racimo y se apilarían en vertical.
            if dib.de_racimo {
                anclado = true;
                ancla_parrafo = !diapositiva;
            }
            let mut detras = es_banda_pagina || es_tarjeta_blanca;
            if anclar_fondo {
                // El fondo viaja con su contenido: anclado a su
                // párrafo portador (ver anclar_a_parrafo) y detrás
                // del texto.
                anclado = true;
                ancla_parrafo = true;
                if fondo_es_relleno {
                    detras = true;
                }
            }
            Some(Bloque::Forma {
                forma,
                x_pt: bx0,
                y_pt: by0,
                ancho_pt: bx1 - bx0,
                alto_pt: by1 - by0,
                grosor_pt: dib.grosor_pt,
                color_trazo: dib.color_trazo,
                color_relleno: dib.color_relleno,
                con_trazo: dib.con_trazo,
                anclado,
                detras,
                ancla_parrafo,
                rect_original: dib.rect_original,
                polilineas: dib.polilineas.clone(),
                espacio_antes_pt: 0.0,
                texto_dentro: Vec::new(),
                de_racimo: dib.de_racimo,
                punteado: dib.punteado,
            })
        }
        None => {
            // (v0.57, REGLA 5) Marco rasterizado de una imagen: un
            // dibujo sin forma nativa cuya caja pintada CONTIENE la
            // de una imagen de la página (±2 pt, área ≤1.5× — mismo
            // criterio que el marco de imagen de la v0.38, que solo
            // cubría rectángulos nativos) es el marco de esa imagen,
            // no contenido propio. Los marcos de los teléfonos del
            // Chromium son trazos de 36 tramos (no un rectángulo) y
            // salían como contornos vacíos en su propio párrafo,
            // lejos de su captura y desbordando la página. La foto ya
            // muestra esa zona; se descarta antes de rasterizar.
            let (px0, py0, px1, py1) = rect_pintado_dibujo(dib);
            let es_marco_imagen = imagenes.iter().any(|img| {
                let (ix0, iy0, ix1, iy1) = rect_pintado_imagen(img);
                px0 <= ix0 + 2.0
                    && py0 <= iy0 + 2.0
                    && px1 >= ix1 - 2.0
                    && py1 >= iy1 - 2.0
                    && (px1 - px0) * (py1 - py0) <= 1.5 * (ix1 - ix0) * (iy1 - iy0)
            });
            if es_marco_imagen {
                reporte.formas_blancas_descartadas += 1;
                return None;
            }
            // Dibujo casi vacío (v0.21): rasterizar_dibujo devuelve
            // None si su tinta es menor que MIN_TINTA; no se emite.
            let Some(png) = crate::raster::rasterizar_dibujo(dib, config).ok()? else {
                reporte.dibujos_vacios_descartados += 1;
                return None;
            };
            let medio = doc.medios.len();
            doc.medios.push(Medio {
                datos: png,
                formato: FormatoImagen::Png,
            });
            reporte.dibujos_rasterizados += 1;
            // (v0.54, REGLA 2) Una imagen agrupada (D2) se ancla a
            // su párrafo portador en sus coordenadas del PDF, en vez
            // de ir en línea: una fila de teléfonos lado a lado se
            // apilaba en vertical en el flujo (cada uno su párrafo)
            // y el Word se inflaba de páginas (el PDF de Chromium:
            // 37 pp en vez de ~14). En diapositivas ya iba anclada
            // (posición absoluta); en documentos normales el ancla es
            // relativa al párrafo, como las formas de la v0.53, y
            // anclar_a_parrafo reserva su altura en el flujo.
            let agrupado = dib.grupo_multicolor.is_some();
            Some(Bloque::Dibujo {
                medio,
                x_pt: dib.x,
                y_pt: dib.y,
                ancho_pt: dib.ancho_pt,
                alto_pt: dib.alto_pt,
                anclado: diapositiva || agrupado,
                ancla_parrafo: agrupado && !diapositiva,
                espacio_antes_pt: 0.0,
            })
        }
    }
}

/// Reconstruye un documento a partir de las páginas extraídas.
/// Líneas de un lote encerradas por un rectángulo (v0.11): todos sus
/// fragmentos dentro (con el margen dado). (v0.39) Ya no exige que la
/// línea tenga un solo segmento: el cuerpo de un cuadro a dos columnas
/// (Cosmos p150, cuadro «Investigación») llega como líneas de 2
/// segmentos y antes quedaba fuera del cuadro. La guarda contra
/// tablas sigue siendo `comparte_base_fuera` + `dibujo_dentro` (una
/// tabla real tiene reglas interiores) y el orden por columnas de
/// `ordenar_lineas_cuadro`.
/// Nº de reglas interiores de un rectángulo con trazo (v0.47, WD):
/// horizontales y verticales que lo cruzan sin ser su borde, es
/// decir, la rejilla de una tabla dibujada dentro del rectángulo.
/// Una regla cuenta si cae estrictamente dentro (a más de 1 pt del
/// borde: el borde propio del rectángulo también genera reglas) y
/// cubre al menos la mitad del ancho (horizontal) o del alto
/// (vertical) del rectángulo. Las reglas duplicadas en el mismo
/// nivel (el borde se dibuja dos veces, a 0,5 pt) cuentan una sola
/// vez. Un rectángulo con ≥2 horizontales y ≥1 vertical interiores
/// es una tabla con varias filas y columnas, no un cuadro de texto.
pub(crate) fn rejilla_interior(
    pagina: &crate::pdf_entrada::PaginaExtraida,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
) -> (usize, usize) {
    let ancho = (x1 - x0).max(1.0);
    let alto = (y1 - y0).max(1.0);
    let mut niveles_h: Vec<f32> = Vec::new();
    for r in &pagina.reglas_horizontales {
        if r.y <= y0 + 1.0 || r.y >= y1 - 1.0 {
            continue;
        }
        let cubre = (r.x1.min(x1) - r.x0.max(x0)).max(0.0);
        if cubre >= 0.5 * ancho {
            niveles_h.push(r.y);
        }
    }
    let mut niveles_v: Vec<f32> = Vec::new();
    for r in &pagina.reglas_verticales {
        if r.x <= x0 + 1.0 || r.x >= x1 - 1.0 {
            continue;
        }
        let cubre = (r.y1.min(y1) - r.y0.max(y0)).max(0.0);
        if cubre >= 0.5 * alto {
            niveles_v.push(r.x);
        }
    }
    let contar = |mut v: Vec<f32>| -> usize {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut n = 0;
        let mut ultimo = f32::NEG_INFINITY;
        for x in v {
            if x - ultimo > 1.0 {
                n += 1;
                ultimo = x;
            }
        }
        n
    };
    (contar(niveles_h), contar(niveles_v))
}

pub(crate) fn lineas_dentro_rect(
    lineas: &[Linea],
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    margen: f32,
) -> Vec<Linea> {
    lineas
        .iter()
        .filter(|l| {
            let x_fin = l
                .fragmentos
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max);
            l.x >= x0 + margen
                && x_fin <= x1 - margen
                && l.y - l.tamano >= y0 + 1.0
                && l.y <= y1 - 1.0
        })
        .cloned()
        .collect()
}

/// Ordena las líneas encerradas en un cuadro antes de agruparlas en
/// párrafos (v0.39): si el cuadro tiene varias columnas de texto
/// fluido, las líneas se ordenan por columna (de izquierda a derecha,
/// de arriba abajo) para que la lectura sea por columna y no por
/// renglón (Cosmos p150: el cuerpo del cuadro «Investigación» es a
/// dos columnas; sin esto salía «izquierda derecha izquierda derecha»
/// por renglón). Si las líneas de varios segmentos no forman columnas
/// de texto fluido (p. ej. una tabla sin bordes dentro del rectángulo),
/// solo se conservan las de un segmento, como antes de v0.39, para que
/// la tabla siga su camino normal.
pub(crate) fn ordenar_lineas_cuadro(dentro: &[Linea], config: &Config) -> Vec<Linea> {
    if !dentro.iter().any(|l| segmentos_de_linea(l, config.hueco_segmento_min_pt).len() >= 2) {
        return dentro.to_vec();
    }
    let mut inicios: Vec<f32> = Vec::new();
    for l in dentro {
        for (x, _) in segmentos_de_linea(l, config.hueco_segmento_min_pt) {
            inicios.push(x);
        }
    }
    let usadas = racimos(inicios, 6.0);
    let mut soporte = vec![0usize; usadas.len()];
    for l in dentro {
        let mut vistos = vec![false; usadas.len()];
        for (x, _) in segmentos_de_linea(l, config.hueco_segmento_min_pt) {
            if let Some(k) = usadas.iter().position(|c| (x - *c).abs() <= 6.0) {
                vistos[k] = true;
            }
        }
        for (k, v) in vistos.iter().enumerate() {
            if *v {
                soporte[k] += 1;
            }
        }
    }
    match texto_en_columnas(dentro, &usadas, &soporte, &[], config) {
        // Solo se ordena por columna si todas llevan flujo (ver
        // todas_columnas_con_flujo): una columna extraña corta no
        // reordena el cuadro.
        Some(cols) if todas_columnas_con_flujo(&cols) => {
            cols.into_iter().flatten().collect()
        }
        Some(_) | None => dentro
            .iter()
            .filter(|l| segmentos_de_linea(l, config.hueco_segmento_min_pt).len() == 1)
            .cloned()
            .collect(),
    }
}

/// ¿Alguna línea encerrada comparte su base con una línea que sigue
/// fuera del rectángulo? (v0.11) Si la comparte, el rectángulo es el
/// sombreado o el borde de una celda de tabla (su fila sigue fuera),
/// no un cuadro de texto.
pub(crate) fn comparte_base_fuera(
    lineas: &[Linea],
    dentro: &[Linea],
    x0: f32,
    x1: f32,
    margen: f32,
) -> bool {
    dentro.iter().any(|l| {
        lineas.iter().any(|o| {
            (o.y - l.y).abs() <= 2.5
                && o.fragmentos
                    .iter()
                    .any(|f| f.x < x0 + margen || f.x + f.ancho > x1 - margen)
        })
    })
}

/// Convierte unas líneas encerradas en un cuadro de texto (v0.11):
/// devuelve el bloque y las claves de los fragmentos que hay que
/// quitar del cuerpo. None si las líneas forman otra cosa (tabla).
#[allow(clippy::too_many_arguments)]
/// (v0.94, R145) Radio de esquina medido de un dibujo
/// rectángulo redondeado (0 si esquinas vivas o no encaja): el
/// cuadro de texto que lo sustituye conserva su radio.
fn radio_de_dibujo(d: &crate::pdf_entrada::DibujoVectorial) -> f32 {
    if d.polilineas.len() != 1 {
        return 0.0;
    }
    let mut v = d.polilineas[0].clone();
    if v.len() > 2
        && (v[0].0 - v[v.len() - 1].0).abs() <= 0.05
        && (v[0].1 - v[v.len() - 1].1).abs() <= 0.05
    {
        v.pop();
        crate::pdf_entrada_dibujos::radio_esquina_medida(&v, d.ancho_pt, d.alto_pt)
            .unwrap_or(0.0)
    } else {
        0.0
    }
}

pub(crate) fn construir_cuadro(
    dentro: &[Linea],
    x_pt: f32,
    y_pt: f32,
    ancho_pt: f32,
    alto_pt: f32,
    borde: Option<((u8, u8, u8), f32)>,
    relleno: Option<(u8, u8, u8)>,
    // (v0.94, R145) Radio medido del rectángulo que encierra el
    // texto (0 = esquinas vivas).
    radio_pt: f32,
    estado: &mut EstadoListas,
    muestras_paso: &mut Vec<(f32, f32)>,
    muestras_despues: &mut Vec<(f32, f32)>,
    muestras_despues_lista: &mut Vec<(f32, f32)>,
    config: &Config,
) -> Option<(Bloque, Vec<(f32, f32, String)>)> {
    // (v0.39) Las líneas se ordenan por columna antes de agruparlas
    // (ver ordenar_lineas_cuadro); las claves se sacan de esa misma
    // lista efectiva, para que ningún fragmento se quite del cuerpo
    // sin estar dentro del cuadro.
    let dentro = ordenar_lineas_cuadro(dentro, config);
    let dentro: &[Linea] = &dentro;
    let centro = x_pt + ancho_pt / 2.0;
    let mut primera_local: Option<(f32, f32)> = None;
    let bloques = lineas_a_parrafos(
        dentro,
        estado,
        muestras_paso,
        muestras_despues,
        muestras_despues_lista,
        &mut primera_local,
        None,
        centro,
        1.2,
        0.0,
        &[],
        &[],
        &[],
        (0.0, 0.0, 0.0, 0.0),
        config,
        tamano_cuerpo_pagina(dentro, false),
    );
    let mut parrafos: Vec<ParrafoTexto> = Vec::new();
    for (b, _) in &bloques {
        match b {
            Bloque::Parrafo {
                corridas,
                estilo,
                lista,
                centrado,
                ..
            } => parrafos.push(ParrafoTexto {
                corridas: corridas.clone(),
                estilo: *estilo,
                lista: *lista,
                centrado: *centrado,
            }),
            _ => return None,
        }
    }
    if parrafos.is_empty() {
        return None;
    }
    let claves: Vec<(f32, f32, String)> = dentro
        .iter()
        .flat_map(|l| {
            l.fragmentos
                .iter()
                .map(|f| (f.x, f.y, f.texto.clone()))
        })
        .collect();
    // (v0.43, punto D) La caja no cabe su texto: si el renglón más
    // largo del PDF es más ancho que el rectángulo dibujado, la caja
    // se ensancha hasta ese vano con el margen de fuente sustituta
    // (1.35×, el mismo que en las celdas). Un texto envuelto ya llena
    // la caja y no dispara la regla: su vano es el ancho de la caja.
    let ancho_pt = {
        let mut vano_max = 0.0f32;
        for l in dentro {
            let mut x0 = f32::INFINITY;
            let mut x1 = 0.0f32;
            for f in &l.fragmentos {
                x0 = x0.min(f.x);
                x1 = x1.max(f.x + f.ancho);
            }
            if x0.is_finite() {
                vano_max = vano_max.max(x1 - x0);
            }
        }
        if vano_max > ancho_pt + 0.5 {
            vano_max * 1.35
        } else {
            ancho_pt
        }
    };
    Some((
        Bloque::CuadroTexto {
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
            parrafos,
            borde,
            relleno,
            // Cuadro de texto encerrado por un rectángulo del PDF:
            // como antes (su texto claro se oscurece en el post-pase
            // si no lleva fondo).
            sobre_foto: false,
            rotacion_grados: 0.0,
            // (v0.53) Ancla absoluta por defecto; el pase de anclaje
            // la pasa a párrafo fuera de diapositivas.
            ancla_parrafo: false,
            anclado: true,
            espacio_antes_pt: 0.0,
            radio_pt,
        },
        claves,
    ))
}

/// Detecta cuadros de texto (v0.11): texto encerrado por un rectángulo
/// dibujado (con trazo) o por un relleno de color, que no sea borde de
/// tabla ni fondo de página. Quita los fragmentos del cuadro del cuerpo
/// y devuelve los bloques de cuadro (con su y). `dibujos_usados` marca
/// los rectángulos consumidos para que no se emitan también como formas
/// nativas.
#[allow(clippy::too_many_arguments)]
/// Rectángulo de un relleno como se pintó en el PDF (v0.40,
/// corrección de títulos): si el CropBox lo recortó,
/// `rect_original` trae el rectángulo original; si no, el actual.
/// La detección de cuadros de texto decide con el rectángulo
/// pintado, no con el visible: el recorte mueve el borde superior
/// al borde del CropBox (y=180 en el Cosmos) y con el rectángulo
/// recortado (a) el título que vivía entre el borde pintado y el
/// visible quedaba fuera de su cuadro y perdía su nivel, (b) el
/// centro de una imagen que el rectángulo cubría quedaba por
/// encima del borde recortado y el panel pasaba a ser cuadro, y
/// (c) el cuadro emitido conserva este mismo rectángulo, como en
/// v0.39 (el recorte visible solo afecta a lo que se dibuja como
/// forma o banda, no a la agrupación lógica del texto).
pub(crate) fn rect_pintado_relleno(r: &crate::pdf_entrada::Relleno) -> (f32, f32, f32, f32) {
    r.rect_original.unwrap_or((r.x0, r.y0, r.x1, r.y1))
}

/// Rectángulo de la caja de un dibujo como se pintó (ver
/// rect_pintado_relleno): con la caja recortada, un rectángulo
/// interior aplanado al mismo borde superior ya no estaba
/// «estrictamente dentro» y su rectángulo exterior pasaba a ser
/// cuadro de texto.
pub(crate) fn rect_pintado_dibujo(d: &crate::pdf_entrada::DibujoVectorial) -> (f32, f32, f32, f32) {
    d.rect_original
        .unwrap_or((d.x, d.y, d.x + d.ancho_pt, d.y + d.alto_pt))
}

/// (v0.42, punto 4) Rectángulo de una imagen como se pintó, antes
/// del recorte de su ráster al CropBox (ver `rect_original` en
/// ImagenExtraida): las decisiones que comparan un dibujo con su
/// imagen (respaldo, marco, grupo) usan este rectángulo, porque la
/// caja visible de una foto que cruza el borde ya no coincide con
/// la de su respaldo o su marco; la emisión sigue con el visible.
pub(crate) fn rect_pintado_imagen(img: &crate::pdf_entrada::ImagenExtraida) -> (f32, f32, f32, f32) {
    img.rect_original
        .unwrap_or((img.x, img.y, img.x + img.ancho_pt, img.y + img.alto_pt))
}

/// ¿Son todas estas líneas el pie de una figura (v0.43, Trabajador
/// B)? La primera empieza por «Figura N.» / «Tabla N.» / «Gráfico
/// N.» y las demás son continuaciones (empiezan en minúscula, mismo
/// tamaño ±2 pt). Un rectángulo que solo encierra un pie NO es un
/// cuadro de texto: es el fondo de la figura, y el pie sigue en el
/// flujo para que recoger_figuras_en_columna lo una a su figura (si
/// se hiciera cuadro, el fondo saldría como caja anclada a la página
/// con su altura completa y taparía el cuerpo reabierto — la Fig
/// 47.3 en LO p.244). Un cuadro real (título, cuerpo) no empieza por
/// un pie, así que no se toca.
fn lineas_son_solo_pie(dentro: &[Linea]) -> bool {
    fn texto_linea(l: &Linea) -> String {
        l.fragmentos.iter().map(|f| f.texto.as_str()).collect()
    }
    fn es_pie(texto: &str) -> bool {
        let t = texto.trim_start().to_lowercase();
        for pref in [
            "figura ", "tabla ", "gráfico ", "grafico ", "figure ", "table ",
        ] {
            if let Some(resto) = t.strip_prefix(pref) {
                return resto
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .any(|c| c.is_ascii_digit());
            }
        }
        false
    }
    let Some(primera) = dentro.first() else {
        return false;
    };
    if !es_pie(&texto_linea(primera)) {
        return false;
    }
    let tam0 = primera.tamano;
    dentro.iter().skip(1).all(|l| {
        let t = texto_linea(l);
        let t = t.trim_start();
        // Continuación en minúscula, línea vacía, o línea de
        // crédito («Fuente: ...»), que forma parte del pie.
        (t.is_empty()
            || t.to_lowercase().starts_with("fuente:")
            || t.chars()
                .next()
                .map(|c| c.is_lowercase())
                .unwrap_or(false))
            && (l.tamano - tam0).abs() <= 2.0
    })
}

/// ¿Son todas estas líneas continuaciones de un pie (v0.46, WA)?
/// La primera línea del pie se agrupa a veces con el cuerpo (misma
/// base: «Figura 47.3. ...» comparte renglón con el cuerpo) y el
/// rectángulo solo encierra sus continuaciones: todas empiezan en
/// minúscula (o vacías, o «Fuente:») y comparten tamaño ±2 pt. Un
/// rectángulo alto así no es un cuadro de texto: es el fondo de la
/// figura, y el pie sigue en el flujo (la Fig 47.3 salía como caja
/// anclada a la página con su altura completa y tapaba la columna
/// derecha). El cuerpo de un panel real empieza en mayúscula o es
/// un título, así que no cae aquí.
fn lineas_son_continuacion_pie(dentro: &[Linea]) -> bool {
    fn texto_linea(l: &Linea) -> String {
        l.fragmentos.iter().map(|f| f.texto.as_str()).collect()
    }
    !dentro.is_empty()
        && dentro.iter().all(|l| {
            let t = texto_linea(l);
            let t = t.trim_start();
            (t.is_empty()
                || t.to_lowercase().starts_with("fuente:")
                || t.chars()
                    .next()
                    .map(|c| c.is_lowercase())
                    .unwrap_or(false))
                && (l.tamano - dentro[0].tamano).abs() <= 2.0
        })
}

pub(crate) fn detectar_cuadros_texto(
    cuerpo: &mut Vec<Fragmento>,
    pagina: &crate::pdf_entrada::PaginaExtraida,
    dibujos_usados: &mut std::collections::HashSet<usize>,
    estado: &mut EstadoListas,
    muestras_paso: &mut Vec<(f32, f32)>,
    muestras_despues: &mut Vec<(f32, f32)>,
    muestras_despues_lista: &mut Vec<(f32, f32)>,
    reporte: &mut ReporteReconstruccion,
    config: &Config,
) -> Vec<(Bloque, f32)> {
    let mut cuadros: Vec<(Bloque, f32)> = Vec::new();
    if cuerpo.is_empty() {
        return cuadros;
    }
    let area_pagina = pagina.ancho_pt * pagina.alto_pt;
    let x_min_texto = cuerpo.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
    let x_max_texto = cuerpo
        .iter()
        .map(|f| f.x + f.ancho)
        .fold(0.0f32, f32::max);
    let ancho_texto = (x_max_texto - x_min_texto).max(1.0);
    // ¿Hay algo dibujado estrictamente dentro de este rectángulo? Si lo
    // hay, es una tabla (rejilla interior), no un cuadro. Los
    // rectángulos se comparan como se pintaron (ver
    // rect_pintado_dibujo): con la caja recortada por el CropBox, un
    // rectángulo interior aplanado al mismo borde superior ya no
    // estaría «estrictamente dentro».
    let dibujo_dentro = |x0: f32, y0: f32, x1: f32, y1: f32, salvo: Option<usize>| {
        pagina.dibujos.iter().enumerate().any(|(j, o)| {
            let (ox0, oy0, ox1, oy1) = rect_pintado_dibujo(o);
            Some(j) != salvo
                && ox0 > x0 + 1.0
                && oy0 > y0 + 1.0
                && ox1 < x1 - 1.0
                && oy1 < y1 - 1.0
        })
    };
    // ¿Hay una imagen dentro? Entonces es una figura, no un cuadro.
    // El centro se mide con la caja como se pintó (ver
    // rect_pintado_imagen): el recorte del ráster al CropBox
    // desplaza el centro visible y una figura recortada dejaría de
    // reconocerse como figura.
    let imagen_dentro = |x0: f32, y0: f32, x1: f32, y1: f32| {
        pagina.imagenes.iter().any(|img| {
            let (ix0, iy0, ix1, iy1) = rect_pintado_imagen(img);
            let cx = (ix0 + ix1) / 2.0;
            let cy = (iy0 + iy1) / 2.0;
            cx > x0 && cx < x1 && cy > y0 && cy < y1
        })
    };
    let mut lineas = agrupar_lineas(cuerpo, pagina.alto_efectivo());
    // Rectángulos con trazo. Se decide con la caja como se pintó
    // (ver rect_pintado_dibujo): el recorte del CropBox no cambia
    // qué es un cuadro de texto, solo lo visible.
    for (idx, d) in pagina.dibujos.iter().enumerate() {
        let (x0, y0, x1, y1) = rect_pintado_dibujo(d);
        let (d_ancho, d_alto) = (x1 - x0, y1 - y0);
        // (v0.78, R96) Fila de tarjetas: qué pasa — las tarjetas de
        // indicadores (valor grande + etiqueta) son rectángulos con
        // relleno claro y SIN trazo, en fila de tres o más con la
        // misma banda y huecos entre ellas; al exigir trazo no eran
        // cuadros y su texto salía entrelazado en un párrafo
        // centrado. Por qué la guarda es general: tres o más
        // rectángulos rellenos de tamaño parecido (ancho ≥60, alto
        // ≥40) en la misma banda, separados por hueco (si
        // compartieran borde serían celdas de rejilla, R90), cada
        // uno es una tarjeta y su texto va dentro como cuadro.
        // Comparten base entre tarjetas (el valor de todas va a la
        // misma altura), así que comparte_base_fuera no las veta.
        let es_tarjeta_fila = d.color_relleno.is_some()
            && d_ancho >= 60.0
            && d_alto >= 40.0
            && {
                let banda: Vec<(f32, f32)> = pagina
                    .dibujos
                    .iter()
                    .filter(|o| {
                        o.forma == Some(crate::pdf_entrada::FormaNativa::Rectangulo)
                            && o.color_relleno.is_some()
                    })
                    .map(|o| rect_pintado_dibujo(o))
                    .filter(|(ox0, oy0, ox1, oy1)| {
                        (oy0 - y0).abs() <= 2.0
                            && (oy1 - y1).abs() <= 2.0
                            && ((ox1 - ox0) - d_ancho).abs() <= 0.25 * d_ancho
                    })
                    .map(|(ox0, _, ox1, _)| (ox0, ox1))
                    .collect();
                banda.len() >= 3
                    && banda.iter().all(|(ox0, ox1)| {
                        (ox0 - x0).abs() <= 2.0 || *ox1 < x0 - 2.0 || *ox0 > x1 + 2.0
                    })
            };
        if d.forma != Some(crate::pdf_entrada::FormaNativa::Rectangulo)
            || (!d.con_trazo && !es_tarjeta_fila)
            || dibujos_usados.contains(&idx)
            || d_ancho < 10.0
            || d_alto < 10.0
            || d_ancho * d_alto >= 0.8 * area_pagina
        {
            continue;
        }
        if dibujo_dentro(x0, y0, x1, y1, Some(idx)) || imagen_dentro(x0, y0, x1, y1) {
            continue;
        }
        let mut dentro = lineas_dentro_rect(&lineas, x0, y0, x1, y1, 2.0);
        if es_tarjeta_fila && dentro.is_empty() {
            // (v0.78, R96) El valor y la etiqueta de las tarjetas
            // comparten base entre tarjetas: agrupar_lineas los une
            // en un renglón que cruza toda la fila y ninguna línea
            // cabe entera en una tarjeta. Se recogen los fragmentos
            // cuyo centro cae dentro de esta tarjeta y se reagrupan.
            let frags: Vec<Fragmento> = lineas
                .iter()
                .flat_map(|l| l.fragmentos.iter())
                .filter(|f| {
                    let cx = f.x + f.ancho / 2.0;
                    cx > x0 && cx < x1 && f.y - f.tamano >= y0 && f.y <= y1
                })
                .cloned()
                .collect();
            if !frags.is_empty() {
                dentro = agrupar_lineas(&frags, pagina.alto_efectivo());
            }
        }
        // (v0.47, WD, temporal) Nº de reglas interiores (rejilla):
        // horizontales y verticales que cruzan el rectángulo sin ser
        // su borde, para decidir si es una tabla y no un cuadro.
        let (n_h, n_v) = rejilla_interior(pagina, x0, y0, x1, y1);
        if std::env::var_os("NWISH_DEBUG_REGION").is_some() {
            let txt: String = dentro
                .iter()
                .flat_map(|l| l.fragmentos.iter().map(|f| f.texto.as_str()))
                .collect::<Vec<_>>()
                .join("");
            eprintln!(
                "[cuadro] dibujo rect x0={:.1} y0={:.1} x1={:.1} y1={:.1} dentro={} comparte_base={} rejilla_h={} rejilla_v={} txt={:?}",
                x0,
                y0,
                x1,
                y1,
                dentro.len(),
                comparte_base_fuera(&lineas, &dentro, x0, x1, 2.0),
                n_h,
                n_v,
                txt.chars().take(50).collect::<String>()
            );
        }
        // (v0.47, WD) Rejilla interior: el rectángulo encierra una
        // tabla dibujada (al menos 2 separadores horizontales y 1
        // vertical interiores), no un cuadro de texto: sus líneas
        // siguen en el cuerpo y la tabla se construye por regiones
        // (la boleta: la rejilla de calificaciones y la de
        // observaciones se iban a cajas ancladas y sus filas se
        // solapaban con la tabla; una caja de una sola fila, como la
        // de la firma, tiene un solo separador horizontal y sigue
        // siendo cuadro).
        if n_h >= 2 && n_v >= 1 {
            // (v0.49, W5, C4) El rectángulo encierra una rejilla
            // dibujada: es el borde exterior de su tabla y no se
            // emite además como forma flotante (la boleta: el borde
            // de calificaciones y el de observaciones salían como
            // «Forma 3» y «Forma 7/77» sobre sus tablas, que ya
            // llevan sus propios bordes). Solo con texto dentro y
            // sin ser solo un pie: el borde de una tabla vacía es su
            // única huella y el fondo de una figura no es borde.
            if !dentro.is_empty()
                && !lineas_son_solo_pie(&dentro)
                && !(d_alto > 60.0 && lineas_son_continuacion_pie(&dentro))
            {
                dibujos_usados.insert(idx);
            }
            continue;
        }
        if dentro.is_empty()
            || (!es_tarjeta_fila && comparte_base_fuera(&lineas, &dentro, x0, x1, 2.0))
        {
            continue;
        }
        // (v0.43, Trabajador B) Solo un pie: es el fondo de la
        // figura, no un cuadro (ver lineas_son_solo_pie).
        // (v0.46, WA) Solo continuaciones de un pie en un rectángulo
        // alto: la primera línea se agrupó con el cuerpo y el
        // rectángulo solo encierra el resto del pie (ver
        // lineas_son_continuacion_pie).
        if lineas_son_solo_pie(&dentro)
            || (d_alto > 60.0 && lineas_son_continuacion_pie(&dentro))
        {
            continue;
        }
        if let Some((bloque, claves)) = construir_cuadro(
            &dentro,
            x0,
            y0,
            d_ancho,
            d_alto,
            Some((d.color_trazo, d.grosor_pt)),
            d.color_relleno,
            radio_de_dibujo(d),
            estado,
            muestras_paso,
            muestras_despues,
            muestras_despues_lista,
            config,
        ) {
            cuerpo.retain(|f| {
                !claves
                    .iter()
                    .any(|(x, y, t)| f.x == *x && f.y == *y && f.texto == *t)
            });
            lineas = agrupar_lineas(cuerpo, pagina.alto_efectivo());
            dibujos_usados.insert(idx);
            reporte.cuadros_texto += 1;
            cuadros.push((bloque, y0));
        }
    }
    // Rellenos de color (sin trazo). Se decide con el rectángulo
    // como se pintó (ver rect_pintado_relleno): el recorte del
    // CropBox no cambia qué es un cuadro de texto, solo lo visible.
    for r in &pagina.rellenos {
        let (x0, y0, x1, y1) = rect_pintado_relleno(r);
        let (ancho, alto) = (x1 - x0, y1 - y0);
        // (v0.78, R90) Celda de rejilla, no cuadro: qué pasa — en
        // una tabla con relleno por celda, cada celda es un relleno
        // y las celdas de una banda comparten bordes exactos; la
        // celda cuyo texto va centrado en vertical (su base no
        // coincide con la de las demás celdas de la fila) se
        // detectaba como cuadro de texto y robaba su texto a la
        // tabla, que salía con la celda vacía. Por qué la guarda es
        // general: una banda de tres o más rellenos con la misma
        // y0/y1 y bordes x compartidos es una fila de celdas, no
        // tres cuadros pegados sin hueco; su texto sigue en el
        // cuerpo y la región lo reconstruye como tabla.
        let banda: Vec<(f32, f32)> = pagina
            .rellenos
            .iter()
            .map(|o| rect_pintado_relleno(o))
            .filter(|(_, oy0, _, oy1)| (oy0 - y0).abs() <= 1.0 && (oy1 - y1).abs() <= 1.0)
            .map(|(ox0, _, ox1, _)| (ox0, ox1))
            .collect();
        let es_celda_rejilla = banda.len() >= 3
            && banda.iter().any(|(ox0, ox1)| {
                ((ox1 - x0).abs() <= 1.5 || (ox0 - x1).abs() <= 1.5)
                    && (ox0 - x0).abs() > 1.5
            });
        if es_celda_rejilla {
            continue;
        }
        if ancho < 10.0
            || alto < 10.0
            || ancho * alto >= 0.8 * area_pagina
            || ancho > 0.9 * ancho_texto
        {
            continue;
        }
        if dibujo_dentro(x0, y0, x1, y1, None) || imagen_dentro(x0, y0, x1, y1) {
            continue;
        }
        let dentro = lineas_dentro_rect(&lineas, x0, y0, x1, y1, 3.0);
        if std::env::var_os("NWISH_DEBUG_REGION").is_some() {
            let txt: String = dentro
                .iter()
                .flat_map(|l| l.fragmentos.iter().map(|f| f.texto.as_str()))
                .collect::<Vec<_>>()
                .join("");
            eprintln!(
                "[cuadro] relleno rect x0={:.1} y0={:.1} x1={:.1} y1={:.1} dentro={} comparte_base={} txt={:?}",
                x0,
                y0,
                x1,
                y1,
                dentro.len(),
                comparte_base_fuera(&lineas, &dentro, x0, x1, 3.0),
                txt.chars().take(50).collect::<String>()
            );
        }
        if dentro.is_empty() || comparte_base_fuera(&lineas, &dentro, x0, x1, 3.0) {
            continue;
        }
        // (v0.43, Trabajador B) Solo un pie: es el fondo de la
        // figura, no un cuadro (ver lineas_son_solo_pie).
        // (v0.46, WA) Solo continuaciones de un pie en un rectángulo
        // alto (ver lineas_son_continuacion_pie).
        if lineas_son_solo_pie(&dentro)
            || (alto > 60.0 && lineas_son_continuacion_pie(&dentro))
        {
            continue;
        }
        if let Some((bloque, claves)) = construir_cuadro(
            &dentro,
            x0,
            y0,
            ancho,
            alto,
            None,
            Some(r.color),
            pagina
                .dibujos
                .iter()
                .find(|o| {
                    let (ox0, oy0, ox1, oy1) = rect_pintado_dibujo(o);
                    (ox0 - x0).abs() < 0.5
                        && (oy0 - y0).abs() < 0.5
                        && (ox1 - ox0 - ancho).abs() < 0.5
                        && (oy1 - oy0 - alto).abs() < 0.5
                })
                .map(|o| radio_de_dibujo(o))
                .unwrap_or(0.0),
            estado,
            muestras_paso,
            muestras_despues,
            muestras_despues_lista,
            config,
        ) {
            cuerpo.retain(|f| {
                !claves
                    .iter()
                    .any(|(x, y, t)| f.x == *x && f.y == *y && f.texto == *t)
            });
            lineas = agrupar_lineas(cuerpo, pagina.alto_efectivo());
            // El mismo rectángulo existe también como dibujo vectorial
            // (re f genera dibujo y relleno): se marca como usado para
            // que no salga además como forma nativa. La comparación
            // usa ambos rectángulos como se pintaron.
            for (j, o) in pagina.dibujos.iter().enumerate() {
                let (ox0, oy0, ox1, oy1) = rect_pintado_dibujo(o);
                if o.forma == Some(crate::pdf_entrada::FormaNativa::Rectangulo)
                    && (ox0 - x0).abs() < 0.5
                    && (oy0 - y0).abs() < 0.5
                    && (ox1 - ox0 - ancho).abs() < 0.5
                    && (oy1 - oy0 - alto).abs() < 0.5
                {
                    dibujos_usados.insert(j);
                }
            }
            reporte.cuadros_texto += 1;
            cuadros.push((bloque, y0));
        }
    }
    cuadros
}

#[cfg(test)]
mod pruebas_cuadro_texto {
    use super::*;

    fn fragmento_prueba(texto: &str, x: f32, y: f32, tamano: f32, ancho: f32) -> Fragmento {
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

    #[test]
    fn cuadro_estrecho_se_ensancha_hasta_su_renglon() {
        // (v0.43, punto D) Un renglón de 100 pt dentro de un
        // rectángulo de 40 pt ensancha la caja a 100 × 1.35 = 135 pt.
        let dentro = vec![Linea {
            fragmentos: vec![fragmento_prueba(
                "TEXTO LARGO QUE REBASA LA CAJA",
                10.0,
                100.0,
                10.0,
                100.0,
            )],
            x: 10.0,
            y: 100.0,
            tamano: 10.0,
            capitular: None,
        }];
        let mut estado = EstadoListas::default();
        let mut m1 = Vec::new();
        let mut m2 = Vec::new();
        let mut m3 = Vec::new();
        let config = Config::default();
        let (bloque, _) = construir_cuadro(
            &dentro, 10.0, 90.0, 40.0, 20.0, None, None, 0.0, &mut estado, &mut m1, &mut m2, &mut m3,
            &config,
        )
        .expect("el cuadro debe construirse");
        match bloque {
            Bloque::CuadroTexto { ancho_pt, .. } => {
                assert!((ancho_pt - 135.0).abs() < 0.6, "ancho={}", ancho_pt);
            }
            _ => panic!("se esperaba un CuadroTexto"),
        }
    }

    #[test]
    fn cuadro_que_cabe_no_se_mueve() {
        // Un renglón de 30 pt dentro de un rectángulo de 40 pt queda
        // como está.
        let dentro = vec![Linea {
            fragmentos: vec![fragmento_prueba("TEXTO CORTO", 10.0, 100.0, 10.0, 30.0)],
            x: 10.0,
            y: 100.0,
            tamano: 10.0,
            capitular: None,
        }];
        let mut estado = EstadoListas::default();
        let mut m1 = Vec::new();
        let mut m2 = Vec::new();
        let mut m3 = Vec::new();
        let config = Config::default();
        let (bloque, _) = construir_cuadro(
            &dentro, 10.0, 90.0, 40.0, 20.0, None, None, 0.0, &mut estado, &mut m1, &mut m2, &mut m3,
            &config,
        )
        .expect("el cuadro debe construirse");
        match bloque {
            Bloque::CuadroTexto { ancho_pt, .. } => {
                assert!((ancho_pt - 40.0).abs() < 0.01, "ancho={}", ancho_pt);
            }
            _ => panic!("se esperaba un CuadroTexto"),
        }
    }
}

#[cfg(test)]
mod pruebas_fondo_medido_v046 {
    use super::*;

    fn dibujo_rect(
        x: f32,
        y: f32,
        ancho: f32,
        alto: f32,
        con_trazo: bool,
        relleno: Option<(u8, u8, u8)>,
    ) -> crate::pdf_entrada::DibujoVectorial {
        crate::pdf_entrada::DibujoVectorial {
            x,
            y,
            ancho_pt: ancho,
            alto_pt: alto,
            color_trazo: (25, 72, 160),
            grosor_pt: 1.0,
            con_trazo,
            color_relleno: relleno,
            con_relleno: relleno.is_some(),
            forma: Some(crate::pdf_entrada::FormaNativa::Rectangulo),
            polilineas: vec![],
            orden: 0,
            rect_original: None,
            grupo_multicolor: None,
            de_racimo: false,
        punteado: None,
        }
    }

    fn frag(texto: &str, x: f32, y: f32, tamano: f32, ancho: f32) -> Fragmento {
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

    fn linea(texto: &str, x: f32, y: f32, tamano: f32, ancho: f32) -> Linea {
        Linea {
            fragmentos: vec![frag(texto, x, y, tamano, ancho)],
            x,
            y,
            tamano,
            capitular: None,
        }
    }

    fn forma_de(b: Option<Bloque>) -> Bloque {
        b.expect("el rectángulo debe emitirse como forma")
    }

    #[test]
    fn panel_de_figura_con_pie_se_recorta_a_su_tramo() {
        // Cosmos p202, Fig 47.3: panel azul 205×475 pt con solo el
        // pie dentro (3 líneas a 8,5 pt, y 362,7..388,6).
        // (v0.48, W2) El panel sale de aquí con su caja medida
        // (475 pt, anclado detrás): el recorte a su tramo ya NO se
        // hace aquí — un fondo anclado no ocupa flujo, y recortarlo
        // aquí perdía su borde inferior medido antes de que recoger
        // lo viera (la Fig 15.4 quedaba sin su panel). El recorte
        // vive en recoger (recorta el fondo al grupo, v0.46) y el
        // anclaje a su pie solo devuelve el borde medido cuando la
        // franja bajo el grupo no trae texto (REGLA 2): la Fig 47.3
        // sigue saliendo como barra de 36,8 pt sobre su pie, sin
        // tapar la columna derecha.
        let dib = dibujo_rect(406.8, 73.6, 205.0, 475.0, false, Some((25, 72, 160)));
        let frags = [
            frag("Figura 47.3. Mapa. Distribución en tres", 420.5, 368.1, 8.5, 130.0),
            frag("dimensiones de galaxias obtenida a partir", 420.5, 378.3, 8.5, 140.0),
            frag("de los datos del proyecto 2dF.", 420.5, 388.6, 8.5, 100.0),
        ];
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(
            &dib, false, false, &[], 612.0, 0.0, &frags, f32::INFINITY, &mut doc, &mut reporte,
            &Config::default(),
        );
        match forma_de(b) {
            Bloque::Forma {
                y_pt,
                alto_pt,
                anclado,
                detras,
                ancla_parrafo,
                ..
            } => {
                assert!(anclado && detras && ancla_parrafo, "el panel va anclado detrás");
                assert!((y_pt - 73.6).abs() < 0.6, "y_pt={}", y_pt);
                assert!((alto_pt - 475.0).abs() < 0.6, "alto_pt={}", alto_pt);
            }
            otro => panic!("se esperaba una Forma, hay {:?}", otro),
        }
    }

    #[test]
    fn marco_alto_con_texto_se_ancla_sin_recortar() {
        // Cosmos p75, Fig 15.4: marco con trazo 162×425 pt con el
        // título, el cuerpo y el crédito dentro (tramo ~415 pt). En
        // línea ocupaba 425 pt de flujo arriba a la izquierda y
        // empujaba la foto hasta cortarla al pie; anclado viaja con
        // su contenido y conserva su caja (su borde ES el dibujo).
        let dib = dibujo_rect(397.5, 73.7, 162.0, 425.0, true, None);
        let frags = [
            frag("Titán, al descubierto", 405.9, 88.9, 11.3, 106.0),
            frag("El espectrómetro VIMS, alojado en la", 405.9, 109.5, 10.0, 130.0),
            frag("podría haber sido la Tierra hace miles", 405.9, 303.9, 10.0, 130.0),
            frag("Fuente: NASA/ESA/ASI.", 407.5, 490.7, 7.0, 76.0),
        ];
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(
            &dib, false, false, &[], 612.0, 0.0, &frags, f32::INFINITY, &mut doc, &mut reporte,
            &Config::default(),
        );
        match forma_de(b) {
            Bloque::Forma {
                y_pt,
                alto_pt,
                anclado,
                detras,
                ancla_parrafo,
                ..
            } => {
                assert!(anclado && ancla_parrafo, "el marco va anclado a su párrafo");
                assert!(!detras, "un marco de solo trazo no va detrás");
                assert!((y_pt - 73.7).abs() < 0.1, "y_pt={}", y_pt);
                assert!((alto_pt - 425.0).abs() < 0.1, "alto_pt={}", alto_pt);
            }
            otro => panic!("se esperaba una Forma, hay {:?}", otro),
        }
    }

    #[test]
    fn tarjeta_cenida_no_se_recorta() {
        // Una tarjeta de 70 pt con su texto dentro (tramo 61 pt)
        // conserva su caja: el recorte solo dispara con holgura.
        // (El texto va entero dentro del rectángulo: su primera base
        // es y=100 y su ascendente llega a y=90, el borde superior.)
        let dib = dibujo_rect(100.0, 85.0, 200.0, 70.0, false, Some((25, 72, 160)));
        let frags = [
            frag("Primera línea de la tarjeta", 110.0, 100.0, 10.0, 150.0),
            frag("segunda línea de la tarjeta", 110.0, 124.0, 10.0, 150.0),
            frag("última línea de la tarjeta", 110.0, 148.0, 10.0, 150.0),
        ];
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(
            &dib, false, false, &[], 612.0, 0.0, &frags, f32::INFINITY, &mut doc, &mut reporte,
            &Config::default(),
        );
        match forma_de(b) {
            Bloque::Forma {
                y_pt, alto_pt, ..
            } => {
                assert!((y_pt - 85.0).abs() < 0.1, "y_pt={}", y_pt);
                assert!((alto_pt - 70.0).abs() < 0.1, "alto_pt={}", alto_pt);
            }
            otro => panic!("se esperaba una Forma, hay {:?}", otro),
        }
    }

    #[test]
    fn rectangulo_sin_contenido_no_se_ancla() {
        // Un panel alto sin texto ni figuras dentro sigue en línea:
        // no hay contenido al que anclarlo.
        let dib = dibujo_rect(100.0, 100.0, 200.0, 300.0, false, Some((25, 72, 160)));
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(
            &dib, false, false, &[], 612.0, 0.0, &[], f32::INFINITY, &mut doc, &mut reporte,
            &Config::default(),
        );
        match forma_de(b) {
            Bloque::Forma { anclado, .. } => {
                assert!(!anclado, "sin contenido no se ancla");
            }
            otro => panic!("se esperaba una Forma, hay {:?}", otro),
        }
    }

    #[test]
    fn panel_en_diapositiva_no_se_recorta() {
        // En diapositiva la posición absoluta manda: el panel no se
        // recorta a su tramo (su caja ES el diseño de la diapositiva).
        let dib = dibujo_rect(406.8, 73.6, 205.0, 475.0, false, Some((25, 72, 160)));
        let frags = [frag("dimensiones de galaxias obtenida a partir", 420.5, 378.3, 8.5, 140.0)];
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(
            &dib, true, false, &[], 612.0, 0.0, &frags, f32::INFINITY, &mut doc, &mut reporte,
            &Config::default(),
        );
        match forma_de(b) {
            Bloque::Forma {
                alto_pt,
                ancla_parrafo,
                ..
            } => {
                assert!(!ancla_parrafo, "en diapositiva no hay ancla a párrafo");
                assert!((alto_pt - 475.0).abs() < 0.1, "alto_pt={}", alto_pt);
            }
            otro => panic!("se esperaba una Forma, hay {:?}", otro),
        }
    }

    #[test]
    fn continuacion_de_pie_son_solo_minusculas() {
        // Fig 47.3: la primera línea del pie se agrupó con el cuerpo
        // y el rectángulo solo encierra sus continuaciones.
        let cont = [
            linea("dimensiones de galaxias obtenida a partir", 420.5, 378.3, 8.5, 140.0),
            linea("de los datos del proyecto 2dF.", 420.5, 388.6, 8.5, 100.0),
        ];
        assert!(lineas_son_continuacion_pie(&cont));
        let con_inicio = [linea("Figura 47.3. Mapa. Distribución en tres", 420.5, 368.1, 8.5, 130.0)];
        assert!(!lineas_son_continuacion_pie(&con_inicio));
        let cuerpo = [
            linea("El espectro del Sol", 290.6, 86.4, 10.0, 70.0),
            linea("Luz solar", 235.4, 87.9, 8.0, 30.0),
        ];
        assert!(!lineas_son_continuacion_pie(&cuerpo));
        let mixto = [
            linea("dimensiones de galaxias obtenida a partir", 420.5, 378.3, 8.5, 140.0),
            linea("De los datos del proyecto 2dF.", 420.5, 388.6, 8.5, 100.0),
        ];
        assert!(!lineas_son_continuacion_pie(&mixto));
    }

    fn dibujo_agrupado(
        x: f32,
        y: f32,
        ancho: f32,
        alto: f32,
    ) -> crate::pdf_entrada::DibujoVectorial {
        // Teléfono de juguete como grupo D2: cuerpo oscuro + pantalla
        // blanca, sin forma nativa (forma: None) y con sus piezas en
        // grupo_multicolor, como sale de agrupar_dibujos_densos. Las
        // piezas llevan su polilínea de rectángulo (coordenadas
        // locales): sin ella el rasterizador no pinta nada y el
        // dibujo se descarta por falta de tinta.
        let rect = |w: f32, h: f32| {
            vec![vec![
                (0.0, 0.0),
                (w, 0.0),
                (w, h),
                (0.0, h),
                (0.0, 0.0),
            ]]
        };
        let mut cuerpo = dibujo_rect(x, y, ancho, alto, false, Some((60, 10, 30)));
        cuerpo.orden = 1;
        cuerpo.polilineas = rect(ancho, alto);
        let mut pantalla =
            dibujo_rect(x, y + 24.0, ancho, alto - 24.0, false, Some((255, 255, 255)));
        pantalla.orden = 2;
        pantalla.polilineas = rect(ancho, alto - 24.0);
        let mut grupo = dibujo_rect(x, y, ancho, alto, false, Some((60, 10, 30)));
        grupo.forma = None;
        grupo.grupo_multicolor = Some(vec![cuerpo, pantalla]);
        grupo
    }

    #[test]
    fn dibujo_agrupado_sale_anclado_a_su_parrafo() {
        // (v0.54, REGLA 2) Una imagen agrupada (D2) en documento
        // normal sale anclada a su párrafo portador (anclado y
        // ancla_parrafo), en sus coordenadas del PDF: en línea se
        // apilaba con sus hermanas y el Word se inflaba de páginas.
        // En diapositiva ya iba anclada, pero absoluta de página
        // (ancla_parrafo en falso).
        let dib = dibujo_agrupado(30.0, 352.0, 119.0, 255.0);
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(
            &dib, false, false, &[], 612.0, 0.0, &[], f32::INFINITY, &mut doc, &mut reporte,
            &Config::default(),
        );
        match b.expect("el dibujo agrupado debe emitirse") {
            Bloque::Dibujo {
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                anclado,
                ancla_parrafo,
                ..
            } => {
                assert!(anclado && ancla_parrafo, "el grupo va anclado a su párrafo");
                assert!((x_pt - 30.0).abs() < 0.1, "x_pt={}", x_pt);
                assert!((y_pt - 352.0).abs() < 0.1, "y_pt={}", y_pt);
                assert!((ancho_pt - 119.0).abs() < 0.1, "ancho_pt={}", ancho_pt);
                assert!((alto_pt - 255.0).abs() < 0.1, "alto_pt={}", alto_pt);
            }
            otro => panic!("se esperaba un Dibujo, hay {:?}", otro),
        }
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(
            &dib, true, false, &[], 612.0, 0.0, &[], f32::INFINITY, &mut doc, &mut reporte,
            &Config::default(),
        );
        match b.expect("el dibujo agrupado debe emitirse en diapositiva") {
            Bloque::Dibujo {
                anclado,
                ancla_parrafo,
                ..
            } => {
                assert!(anclado, "en diapositiva va anclado");
                assert!(!ancla_parrafo, "en diapositiva el ancla es absoluta de página");
            }
            otro => panic!("se esperaba un Dibujo, hay {:?}", otro),
        }
    }

    #[test]
    fn dibujo_sin_agrupar_sigue_en_linea() {
        // Control (v0.54, REGLA 2): un dibujo rasterizado SIN grupo
        // (forma: None, grupo_multicolor: None) sigue en línea en
        // documento normal: solo los grupos se anclan. La polilínea
        // del rectángulo es su tinta: sin ella el rasterizador lo
        // descarta por vacío.
        let mut dib = dibujo_rect(30.0, 352.0, 119.0, 255.0, false, Some((60, 10, 30)));
        dib.forma = None;
        dib.polilineas = vec![vec![
            (0.0, 0.0),
            (119.0, 0.0),
            (119.0, 255.0),
            (0.0, 255.0),
            (0.0, 0.0),
        ]];
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(
            &dib, false, false, &[], 612.0, 0.0, &[], f32::INFINITY, &mut doc, &mut reporte,
            &Config::default(),
        );
        match b.expect("el dibujo debe emitirse") {
            Bloque::Dibujo {
                anclado,
                ancla_parrafo,
                ..
            } => {
                assert!(!anclado, "sin grupo no se ancla");
                assert!(!ancla_parrafo, "sin grupo no hay ancla a párrafo");
            }
            otro => panic!("se esperaba un Dibujo, hay {:?}", otro),
        }
    }

    fn imagen_en(x: f32, y: f32, ancho: f32, alto: f32) -> crate::pdf_entrada::ImagenExtraida {
        crate::pdf_entrada::ImagenExtraida {
            x,
            y,
            ancho_pt: ancho,
            alto_pt: alto,
            datos: vec![],
            formato: crate::pdf_entrada::FormatoImagen::Png,
            nombre: String::new(),
            id_objeto: (0, 0),
            orden: 0,
            mcid: None,
            descripcion: None,
            ejes_alineados: true,
            espejo_x: false,
            espejo_y: false,
            rect_original: None,
        }
    }

    #[test]
    fn dibujo_rasterizado_marco_de_imagen_se_descarta() {
        // (v0.57, REGLA 5): un dibujo rasterizado cuya caja contiene
        // la de una imagen (±2 pt, área ≤1.5×) es el marco de esa
        // imagen, no contenido propio: se descarta antes de
        // rasterizar, como el rectángulo nativo de la v0.38. El marco
        // del teléfono (119×255) contiene su captura (117×253).
        let mut dib = dibujo_rect(30.0, 352.0, 119.0, 255.0, true, None);
        dib.forma = None;
        dib.polilineas = vec![vec![
            (0.0, 0.0),
            (119.0, 0.0),
            (119.0, 255.0),
            (0.0, 255.0),
            (0.0, 0.0),
        ]];
        let img = imagen_en(31.0, 353.0, 117.0, 253.0);
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(
            &dib, false, false, &[img], 612.0, 0.0, &[], f32::INFINITY, &mut doc, &mut reporte,
            &Config::default(),
        );
        assert!(b.is_none(), "el marco de la imagen debe descartarse");
    }

    #[test]
    fn dibujo_rasterizado_sin_imagen_dentro_se_emite() {
        // Control: el mismo dibujo con una imagen lejos de su caja
        // sigue emitiéndose: el descarte solo dispara cuando la
        // contiene.
        let mut dib = dibujo_rect(30.0, 352.0, 119.0, 255.0, true, None);
        dib.forma = None;
        dib.polilineas = vec![vec![
            (0.0, 0.0),
            (119.0, 0.0),
            (119.0, 255.0),
            (0.0, 255.0),
            (0.0, 0.0),
        ]];
        let img = imagen_en(400.0, 100.0, 50.0, 50.0);
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(
            &dib, false, false, &[img], 612.0, 0.0, &[], f32::INFINITY, &mut doc, &mut reporte,
            &Config::default(),
        );
        assert!(b.is_some(), "sin imagen dentro el dibujo debe emitirse");
    }
}

#[cfg(test)]
mod pruebas_tablas_v045 {
    use super::*;
    use crate::pdf_entrada::{Degradado, ReglaHorizontal, ReglaVertical, Relleno};

    fn frag(texto: &str, x: f32, y: f32, tamano: f32, ancho: f32) -> Fragmento {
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

    fn linea(frags: Vec<Fragmento>, y: f32, tamano: f32) -> Linea {
        let x = frags.first().map(|f| f.x).unwrap_or(0.0);
        Linea {
            fragmentos: frags,
            x,
            y,
            tamano,
            capitular: None,
        }
    }

    /// Región sintética con la forma del padrón (v0.45, R2a/R2b/R2c):
    /// encabezado centrado (NÚMERO/NOMBRE; sin EXPEDIENTE, para que
    /// las filas sin expediente abran fila propia en vez de pegarse
    /// a la anterior por subconjunto de columnas), 2 filas de datos
    /// con número + nombre corto y expediente vacío (R2c), y 2 filas
    /// completas con expediente. Los números van a 140,1 (donde los
    /// pone la exportación de Excel: a 27,2 pt del encabezado, así
    /// que `fusionar_debiles` los une a «NÚMERO», como en el PDF
    /// real). Reglas verticales solo en la banda del encabezado,
    /// como en el padrón, y relleno gris en esa banda.
    fn region_padron() -> (Vec<Linea>, Vec<ReglaHorizontal>, Vec<ReglaVertical>, Vec<Relleno>)
    {
        let t = 15.5;
        let mut region = vec![linea(
            vec![
                frag("NÚMERO", 112.9, 226.3, t, 68.9),
                frag("NOMBRE", 396.1, 226.3, t, 68.9),
            ],
            226.3,
            t,
        )];
        // Filas R2c: nombre corto, expediente vacío.
        for (k, nombre) in ["AL", "BO"].iter().enumerate() {
            let y = 246.0 + k as f32 * 19.7;
            region.push(linea(
                vec![
                    frag("1", 140.1, y, t, 7.2),
                    frag(nombre, 211.1, y, t, 17.0),
                ],
                y,
                t,
            ));
        }
        let nombres = [
            ("GARCIA HERNANDEZ ALEJANDRO", 264.0),
            ("LOPEZ CASTRO BERENICE", 182.0),
        ];
        for (k, (nombre, ancho)) in nombres.iter().enumerate() {
            let y = 285.5 + k as f32 * 19.7;
            region.push(linea(
                vec![
                    frag("3", 140.1, y, t, 7.2),
                    frag(nombre, 211.1, y, t, *ancho),
                    frag("1", 707.4, y, t, 8.5),
                ],
                y,
                t,
            ));
        }
        let reglas = vec![
            ReglaHorizontal {
                y: 211.0,
                x0: 36.6,
                x1: 770.6,
             color: None, grosor_pt: 0.0 },
            ReglaHorizontal {
                y: 231.0,
                x0: 36.6,
                x1: 770.6,
             color: None, grosor_pt: 0.0 },
        ];
        let reglas_v = vec![
            ReglaVertical {
                x: 36.6,
                y0: 211.2,
                y1: 231.1,
             color: None, grosor_pt: 0.0 },
            ReglaVertical {
                x: 84.6,
                y0: 211.2,
                y1: 231.1,
             color: None, grosor_pt: 0.0 },
            ReglaVertical {
                x: 207.7,
                y0: 211.2,
                y1: 231.1,
             color: None, grosor_pt: 0.0 },
            ReglaVertical {
                x: 651.0,
                y0: 211.2,
                y1: 231.1,
             color: None, grosor_pt: 0.0 },
            ReglaVertical {
                x: 770.6,
                y0: 211.2,
                y1: 231.1,
             color: None, grosor_pt: 0.0 },
        ];
        let rellenos = vec![Relleno {
            x0: 36.6,
            y0: 211.2,
            x1: 770.6,
            y1: 231.1,
            color: (191, 191, 191),
            rect_original: None,
        }];
        (region, reglas, reglas_v, rellenos)
    }

    fn convertir_padron() -> Bloque {
        let (region, reglas, reglas_v, rellenos) = region_padron();
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        match region_a_tabla(
            &region,
            &[141.0, 211.0, 707.0],
            792.0,
            &reglas,
            &reglas_v,
            &rellenos,
            &degradados,
            None,
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Tabla(b) => b,
            _ => panic!("se esperaba Tabla para la región del padrón"),
        }
    }

    fn texto_celda(celda: &Celda) -> String {
        celda
            .lineas
            .iter()
            .flat_map(|l| l.iter().map(|c| c.texto.as_str()))
            .collect()
    }

    fn marcar_ocr(lineas: &mut [Linea]) {
        for l in lineas {
            for f in &mut l.fragmentos {
                f.de_ocr = true;
            }
        }
    }

    fn filas_de(b: &Bloque) -> usize {
        if let Bloque::Tabla { filas, .. } = b {
            filas.len()
        } else {
            panic!("se esperaba Tabla")
        }
    }

    #[test]
    fn titulo_con_regla_entre_queda_fuera_de_la_tabla() {
        // (v0.61, R16) Frontera de tabla: si una regla horizontal
        // separa al candidato de la primera fila, el candidato está
        // fuera del borde de la tabla y NO se acepta como título
        // (sale como párrafo antes de la tabla). La región del padrón
        // tiene reglas en y=211 y y=231 y su primera fila en y=226,3:
        // un candidato en y=200 (21 pt, hueco 26,3) queda separado
        // por la regla de y=211.
        let (region, reglas, reglas_v, rellenos) = region_padron();
        let cand = linea(
            vec![frag("Título de la tabla", 112.9, 200.0, 21.0, 150.0)],
            200.0,
            21.0,
        );
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        let bloque = match region_a_tabla(
            &region,
            &[141.0, 211.0, 707.0],
            792.0,
            &reglas,
            &reglas_v,
            &rellenos,
            &degradados,
            Some(cand),
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Tabla(b) => b,
            _ => panic!("se esperaba Tabla para la región del padrón"),
        };
        if let Bloque::Tabla { titulo, .. } = bloque {
            assert!(
                titulo.is_none(),
                "el candidato separado por regla no es título de tabla"
            );
        } else {
            panic!("se esperaba Tabla");
        }
    }

    #[test]
    fn titulo_sin_regla_entre_se_acepta() {
        // (v0.61, R16) Control: sin regla entre el candidato y la
        // primera fila, el comportamiento anterior se mantiene (se
        // acepta como título). Candidato en y=215: entre la regla de
        // y=211 y la primera fila (y=226,3), sin regla entre ambos.
        let (region, reglas, reglas_v, rellenos) = region_padron();
        let cand = linea(
            vec![frag("Título de la tabla", 112.9, 215.0, 21.0, 150.0)],
            215.0,
            21.0,
        );
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        let bloque = match region_a_tabla(
            &region,
            &[141.0, 211.0, 707.0],
            792.0,
            &reglas,
            &reglas_v,
            &rellenos,
            &degradados,
            Some(cand),
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Tabla(b) => b,
            _ => panic!("se esperaba Tabla para la región del padrón"),
        };
        if let Bloque::Tabla { titulo, .. } = bloque {
            assert!(
                titulo.is_some(),
                "sin regla entre candidato y primera fila, se acepta"
            );
        } else {
            panic!("se esperaba Tabla");
        }
    }

    #[test]
    fn r18_lista_referencias_no_es_tabla_sino_columnas() {
        // (v0.61, R18) Región de referencias a dos columnas: 4
        // renglones de 2 segmentos («[1]…»/«[3]…», continuaciones
        // sangradas, «[2]…»/«[4]…»). El texto corrido no pasa el
        // test de continuación de frase (las continuaciones empiezan
        // por nombre propio o «[n]») y antes caía a tabla; ahora es
        // Columnas (izquierda con [1]/[2], derecha con [3]/[4]),
        // para emitir cada entrada como párrafo.
        let region = vec![
            linea(
                vec![
                    frag("[1]Josh Achiam, Steven Adler", 63.0, 100.0, 9.0, 200.0),
                    frag("[3]Anwen Hu, Haiyang Xu", 317.2, 100.0, 9.0, 180.0),
                ],
                100.0,
                9.0,
            ),
            linea(
                vec![
                    frag("mad, Ilge Akkaya, Florencia", 78.4, 111.0, 9.0, 200.0),
                    frag("Yan, Ji Zhang, Qin Jin", 337.2, 111.0, 9.0, 180.0),
                ],
                111.0,
                9.0,
            ),
            linea(
                vec![
                    frag("[2]Open AI. Hello gpt 4o", 63.0, 122.0, 9.0, 180.0),
                    frag("[4]Ayan Banerjee, Sanket", 317.2, 122.0, 9.0, 180.0),
                ],
                122.0,
                9.0,
            ),
            linea(
                vec![
                    frag("2024. Accessed July 24", 78.4, 133.0, 9.0, 150.0),
                    frag("Biswas, Josep Llados", 337.2, 133.0, 9.0, 150.0),
                ],
                133.0,
                9.0,
            ),
        ];
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        let reglas: Vec<ReglaHorizontal> = Vec::new();
        let reglas_v: Vec<ReglaVertical> = Vec::new();
        let rellenos: Vec<Relleno> = Vec::new();
        match region_a_tabla(
            &region,
            &[63.0, 78.4, 317.2, 337.2],
            612.0,
            &reglas,
            &reglas_v,
            &rellenos,
            &degradados,
            None,
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Columnas(cols) => {
                assert_eq!(cols.len(), 2);
                // Izquierda: [1], continuación, [2], continuación.
                assert_eq!(cols[0].len(), 4);
                // Derecha: [3], continuación, [4], continuación.
                assert_eq!(cols[1].len(), 4);
            }
            DestinoRegion::Tabla(_) => panic!("se esperaba Columnas, no Tabla"),
            DestinoRegion::Ninguna => panic!("se esperaba Columnas, no Ninguna"),
        }
    }

    #[test]
    fn r54_bloque_autores_centrado_no_es_tabla() {
        // (v0.70, R54) Bloque de autores: renglones centrados de
        // nombres cortos con huecos, sin rejilla y sin inicios
        // alineados entre renglones. Antes salía como tabla dispersa;
        // ahora es Ninguna (párrafos centrados).
        let region = vec![
            linea(
                vec![
                    frag("Ana Uno1", 110.0, 100.0, 10.0, 70.0),
                    frag("Beto Dos1", 200.0, 100.0, 10.0, 75.0),
                    frag("Cora Tres2", 295.0, 100.0, 10.0, 80.0),
                    frag("Dario Cuatro1", 395.0, 100.0, 10.0, 95.0),
                ],
                100.0,
                10.0,
            ),
            linea(
                vec![
                    frag("Elena Cinco1", 80.0, 116.0, 10.0, 85.0),
                    frag("Fabio Seis1", 185.0, 116.0, 10.0, 80.0),
                    frag("Gala Siete1", 285.0, 116.0, 10.0, 85.0),
                    frag("Hugo Ocho3", 390.0, 116.0, 10.0, 80.0),
                    frag("Iris Nueve1", 490.0, 116.0, 10.0, 60.0),
                ],
                116.0,
                10.0,
            ),
            linea(
                vec![
                    frag("Juan Diez1", 150.0, 132.0, 10.0, 75.0),
                    frag("Kira Once1", 245.0, 132.0, 10.0, 80.0),
                    frag("Luis Doce1", 345.0, 132.0, 10.0, 75.0),
                ],
                132.0,
                10.0,
            ),
            linea(
                vec![
                    frag("1Universidad Alfa", 215.0, 148.0, 8.0, 95.0),
                    frag("2Instituto Beta", 330.0, 148.0, 8.0, 85.0),
                ],
                148.0,
                8.0,
            ),
        ];
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        let reglas: Vec<ReglaHorizontal> = Vec::new();
        let reglas_v: Vec<ReglaVertical> = Vec::new();
        let rellenos: Vec<Relleno> = Vec::new();
        match region_a_tabla(
            &region,
            &[80.0, 110.0, 150.0, 185.0, 200.0, 215.0, 245.0, 285.0, 295.0, 330.0, 345.0, 390.0, 395.0, 490.0],
            612.0,
            &reglas,
            &reglas_v,
            &rellenos,
            &degradados,
            None,
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Ninguna => {}
            DestinoRegion::Tabla(_) => panic!("se esperaba Ninguna, no Tabla"),
            DestinoRegion::Columnas(_) => panic!("se esperaba Ninguna, no Columnas"),
        }
    }

    #[test]
    fn r97_superindice_afiliacion_no_es_dato() {
        // (v0.79, R97) Igual que r54 pero con el dígito de
        // afiliación como fragmento desplazado propio (cadena
        // R93): no debe contar como segmento numérico ni crear
        // tabla espuria de autores.
        let sup = |t: &str, x: f32, y: f32| {
            let mut f = frag(t, x, y, 8.0, 6.0);
            f.desplazamiento = -4.3;
            f
        };
        let region = vec![
            linea(
                vec![
                    frag("Ana Uno", 110.0, 100.0, 10.0, 62.0), sup("1", 174.0, 100.0),
                    frag("Beto Dos", 200.0, 100.0, 10.0, 67.0), sup("1", 269.0, 100.0),
                    frag("Cora Tres", 295.0, 100.0, 10.0, 72.0), sup("2", 369.0, 100.0),
                    frag("Dario Cuatro", 395.0, 100.0, 10.0, 87.0), sup("1", 484.0, 100.0),
                ],
                100.0, 10.0,
            ),
            linea(
                vec![
                    frag("Elena Cinco", 80.0, 116.0, 10.0, 77.0), sup("1", 159.0, 116.0),
                    frag("Fabio Seis", 185.0, 116.0, 10.0, 72.0), sup("1", 259.0, 116.0),
                    frag("Gala Siete", 285.0, 116.0, 10.0, 77.0), sup("3", 364.0, 116.0),
                    frag("Hugo Ocho", 390.0, 116.0, 10.0, 72.0), sup("1", 464.0, 116.0),
                ],
                116.0, 10.0,
            ),
            linea(
                vec![
                    frag("Juan Diez", 150.0, 132.0, 10.0, 67.0), sup("1", 219.0, 132.0),
                    frag("Kira Once", 245.0, 132.0, 10.0, 72.0), sup("1", 319.0, 132.0),
                    frag("Luis Doce", 345.0, 132.0, 10.0, 67.0), sup("1", 414.0, 132.0),
                ],
                132.0, 10.0,
            ),
            linea(
                vec![
                    frag("1Universidad Alfa", 215.0, 148.0, 8.0, 95.0),
                    frag("2Instituto Beta", 330.0, 148.0, 8.0, 85.0),
                ],
                148.0, 8.0,
            ),
        ];
        let config = Config::default();
        let mut muestras = Vec::new();
        match region_a_tabla(
            &region,
            &[80.0, 110.0, 150.0, 185.0, 200.0, 215.0, 245.0, 285.0, 295.0, 330.0, 345.0, 390.0, 395.0],
            612.0, &[], &[], &[], &[], None, &mut muestras, &[], &config,
        ) {
            DestinoRegion::Ninguna => {}
            DestinoRegion::Tabla(_) => panic!("se esperaba Ninguna, no Tabla"),
            DestinoRegion::Columnas(_) => panic!("se esperaba Ninguna, no Columnas"),
        }
    }

    #[test]
    fn region_solo_ocr_no_es_tabla() {
        // (v0.50, W1b) Los fragmentos recuperados por OCR no
        // participan en la detección de tablas: una región formada
        // solo por texto OCR (p. ej. el pie de la p. 230 de Cosmos,
        // que salía como tabla falsa 1x4) no da tabla aunque su
        // geometría alinee columnas.
        let (mut region, reglas, reglas_v, rellenos) = region_padron();
        marcar_ocr(&mut region);
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        match region_a_tabla(
            &region,
            &[141.0, 211.0, 707.0],
            792.0,
            &reglas,
            &reglas_v,
            &rellenos,
            &degradados,
            None,
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Ninguna => {}
            DestinoRegion::Columnas(_) => {}
            DestinoRegion::Tabla(_) => {
                panic!("una región solo con fragmentos OCR no debe dar tabla")
            }
        }
    }

    #[test]
    fn region_mixta_detecta_tabla_con_texto_nativo() {
        // (v0.50, W1b) Una línea OCR suelta dentro de una región con
        // texto nativo no impide la tabla ni cambia sus filas: los
        // fragmentos OCR se retiran y la detección trabaja solo con
        // el texto nativo.
        let (mut region, reglas, reglas_v, rellenos) = region_padron();
        let mut linea_ocr = linea(
            vec![
                frag("basura", 141.0, 900.0, 15.5, 60.0),
                frag("ocr", 211.0, 900.0, 15.5, 40.0),
                frag("suelta", 707.0, 900.0, 15.5, 50.0),
            ],
            900.0,
            15.5,
        );
        marcar_ocr(std::slice::from_mut(&mut linea_ocr));
        region.push(linea_ocr);
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        let esperado = filas_de(&convertir_padron());
        match region_a_tabla(
            &region,
            &[141.0, 211.0, 707.0],
            792.0,
            &reglas,
            &reglas_v,
            &rellenos,
            &degradados,
            None,
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Tabla(b) => assert_eq!(filas_de(&b), esperado),
            DestinoRegion::Ninguna => {
                panic!("la región mixta debía seguir dando tabla")
            }
            DestinoRegion::Columnas(_) => {
                panic!("la región mixta debía seguir dando tabla")
            }
        }
    }

    #[test]
    fn celda_pie_no_se_centra_y_conserva_su_sangria() {
        // (v0.49, W2) La tabla estelar del Cosmos: el pie «Figura
        // 23.5. ...» vive en la columna derecha (406,8..575,4) y su
        // texto es casi simétrico dentro de la columna (márgenes 8,8
        // / 6,0) por casualidad, así que el centrado por celda lo
        // centraba; al escalar el escritor la tabla, el texto
        // empezaba a la izquierda del borde del panel azul y la «n»
        // de «negras» quedaba sobre blanco, invisible. La celda de
        // pie nunca se centra y conserva su sangría medida (8,8 pt).
        let t = 7.2;
        let region = vec![
            linea(
                vec![
                    frag("Clasificación estelar", 56.7, 91.4, 8.2, 100.0),
                    frag(
                        "Figura 23.5. Líneas de Fraunhofer. El espectro",
                        415.6,
                        91.4,
                        t,
                        153.6,
                    ),
                ],
                91.4,
                t,
            ),
            linea(
                vec![
                    frag("Tipo Color y temperatura", 58.7, 101.7, 8.2, 110.0),
                    frag(
                        "de la luz solar aparece atravesado por líneas",
                        415.6,
                        101.7,
                        t,
                        149.8,
                    ),
                ],
                101.7,
                t,
            ),
            linea(
                vec![
                    frag("Estrellas azules violáceas", 98.4, 112.0, 5.7, 90.0),
                    frag(
                        "negras, correspondientes a los elementos que",
                        415.6,
                        112.0,
                        t,
                        153.8,
                    ),
                ],
                112.0,
                t,
            ),
        ];
        let reglas = vec![
            ReglaHorizontal {
                y: 80.0,
                x0: 52.3,
                x1: 575.4,
             color: None, grosor_pt: 0.0 },
            ReglaHorizontal {
                y: 125.0,
                x0: 52.3,
                x1: 575.4,
             color: None, grosor_pt: 0.0 },
        ];
        let reglas_v = vec![
            ReglaVertical {
                x: 52.3,
                y0: 80.0,
                y1: 125.0,
             color: None, grosor_pt: 0.0 },
            ReglaVertical {
                x: 406.8,
                y0: 80.0,
                y1: 125.0,
             color: None, grosor_pt: 0.0 },
            ReglaVertical {
                x: 575.4,
                y0: 80.0,
                y1: 125.0,
             color: None, grosor_pt: 0.0 },
        ];
        let rellenos = vec![Relleno {
            x0: 406.8,
            y0: 73.6,
            x1: 575.4,
            y1: 548.8,
            color: (25, 72, 160),
            rect_original: None,
        }];
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        let bloque = match region_a_tabla(
            &region,
            &[52.3, 406.8],
            612.0,
            &reglas,
            &reglas_v,
            &rellenos,
            &degradados,
            None,
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Tabla(b) => b,
            _ => panic!("se esperaba Tabla para la región estelar"),
        };
        let mut celdas_pie = 0usize;
        let mut revisar = |celdas: &[Celda]| {
            for celda in celdas {
                let txt = texto_celda(celda);
                if txt.contains("Figura 23.5") || txt.contains("negras") {
                    celdas_pie += 1;
                    assert!(
                        celda.es_pie,
                        "la celda del pie debe marcarse es_pie: {:?}",
                        txt
                    );
                    assert!(
                        !celda.centrado,
                        "la celda de pie no se centra: {:?}",
                        txt
                    );
                    assert!(
                        (celda.sangria_izquierda_pt - 8.8).abs() < 1.0,
                        "la celda de pie conserva su sangría medida (8,8 pt): {} en {:?}",
                        celda.sangria_izquierda_pt,
                        txt
                    );
                }
            }
        };
        match &bloque {
            Bloque::Tabla {
                encabezado, filas, ..
            } => {
                if let Some(enc) = encabezado {
                    revisar(enc);
                }
                for fila in filas {
                    revisar(fila);
                }
            }
            _ => panic!("se esperaba Tabla"),
        }
        assert!(
            celdas_pie >= 2,
            "deben encontrarse al menos las dos celdas del pie, hay {}",
            celdas_pie
        );
    }

    #[test]
    fn padron_rejilla_48_123_443_119() {
        // R2a (NOMBRE se fusiona con los nombres) + R2b (columna
        // vacía A con borde exterior en 36,6): la rejilla es la real
        // del PDF, no 123/184/246/133.
        let bloque = convertir_padron();
        match bloque {
            Bloque::Tabla { anchos_pt, .. } => {
                assert_eq!(anchos_pt.len(), 4, "anchos={:?}", anchos_pt);
                let esperado = [48.0, 123.1, 443.3, 119.6];
                for (i, (a, e)) in anchos_pt.iter().zip(esperado.iter()).enumerate() {
                    assert!(
                        (a - e).abs() < 2.0,
                        "col {}: ancho={} esperado~{} (anchos={:?})",
                        i,
                        a,
                        e,
                        anchos_pt
                    );
                }
            }
            _ => panic!("se esperaba Tabla"),
        }
    }

    #[test]
    fn padron_celda_vacia_hereda_gris_del_encabezado() {
        // R2: la celda vacía A del encabezado hereda el BFBFBF de su
        // fila (el relleno la cubre ≥50% y las 3 celdas con texto lo
        // llevan); antes quedaba blanca.
        let bloque = convertir_padron();
        match bloque {
            Bloque::Tabla { encabezado, .. } => {
                let enc = encabezado.expect("la tabla lleva encabezado");
                assert_eq!(enc.len(), 4, "encabezado={:?}", enc);
                assert_eq!(texto_celda(&enc[0]), "");
                assert_eq!(enc[0].sombreado.as_deref(), Some("BFBFBF"));
                for c in enc.iter().skip(1) {
                    assert_eq!(c.sombreado.as_deref(), Some("BFBFBF"));
                }
                // La 4ª celda del encabezado también está vacía (sin
                // «EXPEDIENTE» en esta región) y hereda igual.
                assert_eq!(texto_celda(&enc[3]), "");
            }
            _ => panic!("se esperaba Tabla"),
        }
    }

    #[test]
    fn padron_nombre_corto_abarea_expediente_vacio() {
        // R2c: el nombre corto de las dos primeras filas abarca la
        // columna de expediente, vacía en esas filas y sin borde
        // dibujado que cubra la fila (las reglas solo cubren el
        // encabezado). El encabezado no abarca: su borde sí cubre.
        let bloque = convertir_padron();
        match bloque {
            Bloque::Tabla { filas, .. } => {
                assert_eq!(filas.len(), 4, "filas={}", filas.len());
                for (k, f) in filas.iter().take(2).enumerate() {
                    assert_eq!(f.len(), 3, "fila {} fusionada tiene 3 celdas", k);
                    assert_eq!(texto_celda(&f[2]), if k == 0 { "AL" } else { "BO" });
                    assert_eq!(f[2].grid_span, 2);
                }
                // Las filas completas no fusionan: su expediente trae texto.
                for f in filas.iter().skip(2) {
                    assert_eq!(f.len(), 4);
                    assert!(f.iter().all(|c| c.grid_span == 1));
                }
            }
            _ => panic!("se esperaba Tabla"),
        }
    }

    #[test]
    fn padron_expediente_58_y_58_1_no_se_parte() {
        // (v0.46, R1) El expediente centrado con valores de distinta
        // longitud («58» [703, 720,1] ×5 filas y «58.1» [694,5, 728,6]
        // ×6, mismo centro 711,55, soportes comparables) es UNA
        // columna: sin la fusión por solape entre fuertes comparables
        // salían 5 columnas (53,9+66,2).
        let t = 15.5;
        let (_r, reglas, reglas_v, rellenos) = region_padron();
        let mut region = vec![linea(
            vec![
                frag("NÚMERO", 112.9, 226.3, t, 68.9),
                frag("NOMBRE", 396.1, 226.3, t, 68.9),
            ],
            226.3,
            t,
        )];
        for k in 0..11 {
            let y = 246.0 + k as f32 * 19.7;
            let (exp, x, ancho) = if k < 5 {
                ("58", 703.0, 17.1)
            } else {
                ("58.1", 694.5, 34.2)
            };
            region.push(linea(
                vec![
                    frag("1", 140.1, y, t, 7.2),
                    frag("GARCIA HERNANDEZ ALEJANDRO", 211.1, y, t, 280.0),
                    frag(exp, x, y, t, ancho),
                ],
                y,
                t,
            ));
        }
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        match region_a_tabla(
            &region,
            &[141.0, 211.0, 707.0],
            792.0,
            &reglas,
            &reglas_v,
            &rellenos,
            &degradados,
            None,
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Tabla(b) => match b {
                Bloque::Tabla { anchos_pt, .. } => {
                    assert_eq!(anchos_pt.len(), 4, "anchos={:?}", anchos_pt);
                    assert!(
                        (anchos_pt[3] - 120.0).abs() < 5.0,
                        "expediente entero~120, anchos={:?}",
                        anchos_pt
                    );
                }
                _ => panic!("se esperaba Tabla"),
            },
            _ => panic!("se esperaba Tabla para la región del padrón"),
        }
    }

    #[test]
    fn padron_expediente_143_145_no_se_parte_con_reparto_desigual() {
        // (v0.46, R1, p. 727) El mismo caso con reparto desigual:
        // «143 PSIQ» [677,4, 745,7] ×7 filas y «145 A» [690,3, 733,0]
        // ×23 (mismo centro 711,55, soportes 7/23): sin la fusión por
        // solape entre fuertes la columna se partía en 41,7+78,3.
        let t = 15.5;
        let (_r, reglas, reglas_v, rellenos) = region_padron();
        let mut region = vec![linea(
            vec![
                frag("NÚMERO", 112.9, 226.3, t, 68.9),
                frag("NOMBRE", 396.1, 226.3, t, 68.9),
            ],
            226.3,
            t,
        )];
        for k in 0..30 {
            let y = 246.0 + k as f32 * 19.7;
            let (exp, x, ancho) = if k < 7 {
                ("143 PSIQ", 677.4, 68.3)
            } else {
                ("145 A", 690.3, 42.7)
            };
            region.push(linea(
                vec![
                    frag("1", 140.1, y, t, 7.2),
                    frag("GARCIA HERNANDEZ ALEJANDRO", 211.1, y, t, 280.0),
                    frag(exp, x, y, t, ancho),
                ],
                y,
                t,
            ));
        }
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        match region_a_tabla(
            &region,
            &[141.0, 211.0, 707.0],
            792.0,
            &reglas,
            &reglas_v,
            &rellenos,
            &degradados,
            None,
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Tabla(b) => match b {
                Bloque::Tabla { anchos_pt, .. } => {
                    assert_eq!(anchos_pt.len(), 4, "anchos={:?}", anchos_pt);
                    assert!(
                        (anchos_pt[3] - 120.0).abs() < 5.0,
                        "expediente entero~120, anchos={:?}",
                        anchos_pt
                    );
                }
                _ => panic!("se esperaba Tabla"),
            },
            _ => panic!("se esperaba Tabla para la región del padrón"),
        }
    }

    #[test]
    fn padron_fantasma_nombre_corto_se_fusiona() {
        // (v0.46, R2) El encabezado «NOMBRE» [396,1, 465] con los
        // datos más cortos de lo habitual (el nombre más largo termina
        // en 450,2; solape 78,5%) se fusiona con la columna de nombres:
        // con el 80% quedaba como columna fantasma y la rejilla salía
        // 48/123/184,4/258,9/120.
        let t = 15.5;
        let (_r, reglas, reglas_v, rellenos) = region_padron();
        let mut region = vec![linea(
            vec![
                frag("NÚMERO", 112.9, 226.3, t, 68.9),
                frag("NOMBRE", 396.1, 226.3, t, 68.9),
            ],
            226.3,
            t,
        )];
        for k in 0..4 {
            let y = 246.0 + k as f32 * 19.7;
            region.push(linea(
                vec![
                    frag("1", 140.1, y, t, 7.2),
                    frag("GARCIA HERNANDEZ", 211.1, y, t, 239.1),
                    frag("1", 707.4, y, t, 8.5),
                ],
                y,
                t,
            ));
        }
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        match region_a_tabla(
            &region,
            &[141.0, 211.0, 707.0],
            792.0,
            &reglas,
            &reglas_v,
            &rellenos,
            &degradados,
            None,
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Tabla(b) => match b {
                Bloque::Tabla { anchos_pt, .. } => {
                    assert_eq!(anchos_pt.len(), 4, "anchos={:?}", anchos_pt);
                }
                _ => panic!("se esperaba Tabla"),
            },
            _ => panic!("se esperaba Tabla para la región del padrón"),
        }
    }

    #[test]
    fn texto_tres_columnas_no_es_tabla() {
        // (v0.45) Tres columnas de prosa (Cosmos p. 83) se aceptan
        // como texto en columnas: con el 40% absoluto ninguna columna
        // llegaba (~1/3 cada una) y la región se degradaba a párrafos
        // con las columnas pegadas.
        let t = 11.0;
        let cols = [52.6, 219.9, 398.4];
        let textos = [
            "las lunas pastoras",
            "algunas de las claves",
            "los satélites regulares",
            "y los anillos de",
            "los compuestos entre",
            "otros elementos los",
            "que orbitan en el",
            "mismo plano que",
            "sus lunas pastoras",
        ];
        let mut region = Vec::new();
        for (k, txt) in textos.iter().enumerate() {
            let x = cols[k % 3];
            let y = 100.0 + (k / 3) as f32 * 14.0;
            region.push(linea(vec![frag(txt, x, y, t, 120.0)], y, t));
        }
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        match region_a_tabla(
            &region,
            &cols,
            612.0,
            &[],
            &[],
            &[],
            &degradados,
            None,
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Columnas(c) => {
                assert_eq!(c.len(), 3, "columnas={}", c.len());
            }
            _ => panic!("se esperaban Columnas para la región de 3 columnas"),
        }
    }
}

#[cfg(test)]
mod pruebas_wd_v048 {
    use super::*;
    use crate::pdf_entrada::{Degradado, ReglaHorizontal, ReglaVertical};

    fn frag(texto: &str, x: f32, y: f32, tamano: f32, ancho: f32) -> Fragmento {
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

    fn linea(frags: Vec<Fragmento>, y: f32, tamano: f32) -> Linea {
        let x = frags.first().map(|f| f.x).unwrap_or(0.0);
        Linea {
            fragmentos: frags,
            x,
            y,
            tamano,
            capitular: None,
        }
    }

    fn texto_celda(celda: &Celda) -> String {
        celda
            .lineas
            .iter()
            .flat_map(|l| l.iter().map(|c| c.texto.as_str()))
            .collect()
    }

    /// Convierte una región sintética con `region_a_tabla` y exige
    /// que salga una tabla (no columnas ni párrafos).
    fn convertir(
        region: &[Linea],
        columnas: &[f32],
        reglas: &[ReglaHorizontal],
        reglas_v: &[ReglaVertical],
    ) -> Bloque {
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        match region_a_tabla(
            region,
            columnas,
            612.0,
            reglas,
            reglas_v,
            &[],
            &degradados,
            None,
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Tabla(b) => b,
            _ => panic!("se esperaba Tabla para la región sintética"),
        }
    }

    fn tabla_de(bloque: Bloque) -> (Vec<f32>, Option<Vec<Celda>>, Vec<Vec<Celda>>) {
        match bloque {
            Bloque::Tabla {
                anchos_pt,
                encabezado,
                filas,
                ..
            } => (anchos_pt, encabezado, filas),
            _ => panic!("se esperaba Tabla"),
        }
    }

    fn regla_h(y: f32, x0: f32, x1: f32) -> ReglaHorizontal {
        ReglaHorizontal { y, x0, x1, color: None, grosor_pt: 0.0 }
    }

    fn regla_v(x: f32, y0: f32, y1: f32) -> ReglaVertical {
        ReglaVertical { x, y0, y1, color: None, grosor_pt: 0.0 }
    }

    // ---- WD Fix B1: invariante de racimos ----

    /// Región de 3 columnas donde el encabezado de la columna central
    /// va desplazado a la izquierda respecto a sus datos (racimo
    /// débil que se fusiona con su columna fuerte).
    fn region_b1(desplaza_der: bool) -> (Vec<Linea>, Vec<f32>) {
        let t = 10.0;
        let x_enc = if desplaza_der { 340.0 } else { 297.0 };
        let mut region = vec![linea(
            vec![
                frag("CAMPO", 100.0, 100.0, t, 40.0),
                frag("LENGUAJE", x_enc, 100.0, t, 55.0),
                frag("NOTA", 500.0, 100.0, t, 30.0),
            ],
            100.0,
            t,
        )];
        for (k, (a, nota, c)) in
            [("A1", "9.0", "A"), ("A2", "8.5", "B"), ("A3", "7.0", "C")]
                .iter()
                .enumerate()
        {
            let y = 112.0 + k as f32 * 12.0;
            region.push(linea(
                vec![
                    frag(a, 100.0, y, t, 15.0),
                    frag(nota, 318.5, y, t, 18.0),
                    frag(c, 500.0, y, t, 10.0),
                ],
                y,
                t,
            ));
        }
        (region, vec![100.0, 313.0, 500.0])
    }

    #[test]
    fn wd_b1_encabezado_desplazado_a_la_izquierda_ordena_columnas() {
        // (v0.47, WD, Fix B1) El encabezado «LENGUAJE» a 297 se
        // fusiona con sus datos a 318,5; tras la fusión las columnas
        // tienen que salir de izquierda a derecha, con el encabezado
        // en su columna y no en la vecina.
        let (region, columnas) = region_b1(false);
        let (anchos, encabezado, filas) = tabla_de(convertir(&region, &columnas, &[], &[]));
        assert_eq!(anchos.len(), 3, "anchos={:?}", anchos);
        // El orden izquierda-derecha es la posición de cada texto en
        // su columna, no el ancho: el encabezado desplazado tiene que
        // caer en la columna central, entre CAMPO y NOTA.
        let enc = encabezado.expect("la tabla lleva encabezado");
        assert_eq!(texto_celda(&enc[0]), "CAMPO");
        assert_eq!(texto_celda(&enc[1]), "LENGUAJE");
        assert_eq!(texto_celda(&enc[2]), "NOTA");
        assert_eq!(texto_celda(&filas[0][0]), "A1");
        assert_eq!(texto_celda(&filas[0][1]), "9.0");
        assert_eq!(texto_celda(&filas[2][1]), "7.0");
    }

    #[test]
    fn wd_b1_encabezado_desplazado_a_la_derecha_ordena_columnas() {
        // (v0.47, WD, Fix B1) El mismo caso con el encabezado
        // desplazado a la derecha (340 frente a los datos a 318,5):
        // la fusión mueve el centro a la derecha y el orden
        // izquierda-derecha tiene que mantenerse.
        let (region, columnas) = region_b1(true);
        let (anchos, encabezado, filas) = tabla_de(convertir(&region, &columnas, &[], &[]));
        assert_eq!(anchos.len(), 3, "anchos={:?}", anchos);
        let enc = encabezado.expect("la tabla lleva encabezado");
        assert_eq!(texto_celda(&enc[0]), "CAMPO");
        assert_eq!(texto_celda(&enc[1]), "LENGUAJE");
        assert_eq!(texto_celda(&enc[2]), "NOTA");
        assert_eq!(texto_celda(&filas[0][1]), "9.0");
    }

    // ---- WD Fix B2: fusión por celda de la rejilla ----

    /// Región de la boleta: encabezado centrado de una columna
    /// estrecha («PERIODO» a 24) y sus valores («1er» a 37) caen en
    /// la misma celda de la rejilla dibujada (verticales en 20, 100,
    /// 180, 260), con intervalos solapados y centros a 13 pt.
    /// `separa` añade una vertical entre ambos centros;
    /// `lejos` desplaza los valores a 45 (21 pt, sin solape);
    /// `sin_solape` estrecha el encabezado para que no solape.
    fn region_b2(modo: &str) -> (Vec<Linea>, Vec<f32>, Vec<ReglaVertical>) {
        let t = 10.0;
        let (x_dato, ancho_enc) = match modo {
            "lejos" => (45.0, 20.0),
            "sin_solape" => (38.0, 14.0),
            _ => (37.0, 20.0),
        };
        let mut region = vec![
            linea(
                vec![
                    frag("PERIODO", 24.0, 100.0, t, ancho_enc),
                    frag("NOTA", 200.0, 100.0, t, 30.0),
                ],
                100.0,
                t,
            ),
            linea(
                vec![
                    frag("DE EVAL.", 24.0, 112.0, t, ancho_enc),
                    frag("8.5", 200.0, 112.0, t, 18.0),
                ],
                112.0,
                t,
            ),
        ];
        for (k, (marca, nota)) in
            [("1er", "9.0"), ("2do", "8.0"), ("3er", "7.5")]
                .iter()
                .enumerate()
        {
            let y = 124.0 + k as f32 * 12.0;
            region.push(linea(
                vec![
                    frag(marca, x_dato, y, t, 18.0),
                    frag(nota, 200.0, y, t, 18.0),
                ],
                y,
                t,
            ));
        }
        let mut reglas_v = vec![
            regla_v(20.0, 95.0, 160.0),
            regla_v(100.0, 95.0, 160.0),
            regla_v(180.0, 95.0, 160.0),
            regla_v(260.0, 95.0, 160.0),
        ];
        if modo == "separa" {
            reglas_v.push(regla_v(30.0, 95.0, 160.0));
        }
        (region, vec![24.0, 37.0, 200.0], reglas_v)
    }

    #[test]
    fn wd_b2_racimos_en_la_misma_celda_de_rejilla_se_fusionan() {
        // (v0.47, WD, Fix B2) El encabezado centrado y sus valores,
        // en la misma celda de la rejilla, sin regla entre ellos, con
        // intervalos solapados y centros a 13 pt, son UNA columna.
        let (region, columnas, reglas_v) = region_b2("base");
        let (anchos, encabezado, filas) =
            tabla_de(convertir(&region, &columnas, &[], &reglas_v));
        assert_eq!(anchos.len(), 2, "anchos={:?}", anchos);
        let enc = encabezado.expect("la tabla lleva encabezado");
        assert_eq!(texto_celda(&enc[0]), "PERIODO");
        // filas[0] es la segunda línea del encabezado («DE EVAL.»);
        // los valores van en filas[1..].
        assert_eq!(texto_celda(&filas[0][0]), "DE EVAL.");
        assert_eq!(texto_celda(&filas[1][0]), "1er");
        assert_eq!(texto_celda(&filas[3][0]), "3er");
    }

    #[test]
    fn wd_b2_regla_entre_los_racimos_impide_la_fusion() {
        // (v0.47, WD, Fix B2, guarda) Una vertical dibujada entre los
        // dos centros (a 30, entre 24 y 37) los separa: son dos
        // columnas distintas aunque solapen y estén cerca.
        let (region, columnas, reglas_v) = region_b2("separa");
        let (anchos, _, _) = tabla_de(convertir(&region, &columnas, &[], &reglas_v));
        assert_eq!(anchos.len(), 3, "anchos={:?}", anchos);
    }

    #[test]
    fn wd_b2_centros_a_mas_de_15_pt_no_se_fusionan() {
        // (v0.47, WD, Fix B2, guarda) Con los valores a 45 (21 pt del
        // encabezado, sin solape con [24,44]) no hay fusión.
        let (region, columnas, reglas_v) = region_b2("lejos");
        let (anchos, _, _) = tabla_de(convertir(&region, &columnas, &[], &reglas_v));
        assert_eq!(anchos.len(), 3, "anchos={:?}", anchos);
    }

    #[test]
    fn wd_b2_intervalos_sin_solape_no_se_fusionan() {
        // (v0.47, WD, Fix B2, guarda) Con centros a 14 pt pero
        // intervalos que no se solapan ([24,38] y [38,56]), no hay
        // fusión: son dos columnas.
        let (region, columnas, reglas_v) = region_b2("sin_solape");
        let (anchos, _, _) = tabla_de(convertir(&region, &columnas, &[], &reglas_v));
        assert_eq!(anchos.len(), 3, "anchos={:?}", anchos);
    }

    // ---- WD Fix C: continuación envuelta ----

    /// Banda entre dos reglas horizontales con una celda envuelta en
    /// la columna ancla («PROMEDIO» / «FINAL») y su valor en la
    /// columna siguiente, seguida de una fila real.
    fn region_c() -> (Vec<Linea>, Vec<f32>, Vec<ReglaHorizontal>) {
        let t = 10.0;
        let region = vec![
            linea(vec![frag("PROMEDIO", 100.0, 100.0, t, 55.0)], 100.0, t),
            linea(vec![frag("FINAL", 100.0, 106.0, t, 35.0)], 106.0, t),
            linea(vec![frag("9.0", 300.0, 112.0, t, 20.0)], 112.0, t),
            linea(
                vec![
                    frag("ASISTENCIA", 100.0, 125.0, t, 65.0),
                    frag("95%", 300.0, 125.0, t, 20.0),
                ],
                125.0,
                t,
            ),
        ];
        let reglas = vec![regla_h(95.0, 90.0, 400.0), regla_h(160.0, 90.0, 400.0)];
        (region, vec![100.0, 300.0], reglas)
    }

    #[test]
    fn wd_c_renglon_envuelto_en_columna_ancla_no_abre_fila() {
        // (v0.47, WD, Fix C) «FINAL» es la continuación envuelta de
        // la celda «PROMEDIO»: la fila actual solo lleva la columna
        // ancla, así que no abre fila nueva. La tabla tiene 2 filas:
        // (PROMEDIO/FINAL, 9.0) y (ASISTENCIA, 95%).
        let (region, columnas, reglas) = region_c();
        let (anchos, encabezado, filas) = tabla_de(convertir(&region, &columnas, &reglas, &[]));
        assert_eq!(anchos.len(), 2, "anchos={:?}", anchos);
        assert!(encabezado.is_none(), "sin encabezado: 1 segmento");
        assert_eq!(filas.len(), 2, "filas={:?}", filas);
        assert_eq!(texto_celda(&filas[0][0]), "PROMEDIOFINAL");
        assert_eq!(texto_celda(&filas[0][1]), "9.0");
        assert_eq!(texto_celda(&filas[1][0]), "ASISTENCIA");
        assert_eq!(texto_celda(&filas[1][1]), "95%");
    }

    #[test]
    fn wd_c_fila_nueva_con_columnas_completas_si_se_parte() {
        // (v0.47, WD, Fix C, guarda) Una fila nueva real, con la fila
        // anterior ya completa en sus demás columnas, sí se parte:
        // la guarda no traga filas reales. Las dos filas reales
        // quedan separadas: la primera es el encabezado de la tabla
        // (dos renglones de dos segmentos) y la segunda su única
        // fila de datos, no una continuación envuelta de la primera.
        let t = 10.0;
        let region = vec![
            linea(
                vec![
                    frag("PROMEDIO", 100.0, 100.0, t, 55.0),
                    frag("9.0", 300.0, 100.0, t, 20.0),
                ],
                100.0,
                t,
            ),
            linea(
                vec![
                    frag("ASISTENCIA", 100.0, 125.0, t, 65.0),
                    frag("95%", 300.0, 125.0, t, 20.0),
                ],
                125.0,
                t,
            ),
        ];
        let reglas = vec![regla_h(95.0, 90.0, 400.0), regla_h(160.0, 90.0, 400.0)];
        let (_, encabezado, filas) =
            tabla_de(convertir(&region, &[100.0, 300.0], &reglas, &[]));
        let enc = encabezado.expect("la primera fila real es el encabezado");
        assert_eq!(texto_celda(&enc[0]), "PROMEDIO");
        assert_eq!(texto_celda(&enc[1]), "9.0");
        assert_eq!(filas.len(), 1, "filas={:?}", filas);
        assert_eq!(texto_celda(&filas[0][0]), "ASISTENCIA");
        assert_eq!(texto_celda(&filas[0][1]), "95%");
    }

    // ---- WD guarda vMerge ----

    /// Celda de encabezado envuelta en dos renglones («SABERES Y» /
    /// «PENSAMIENTO») seguida de dos filas cuyos valores van solo en
    /// la segunda columna. `con_regla` añade las reglas horizontales
    /// superior, de cierre (y=113, entre el encabezado y la fila 1er)
    /// e inferior.
    fn region_vmerge(con_regla: bool) -> (Vec<Linea>, Vec<f32>, Vec<ReglaHorizontal>) {
        let t = 10.0;
        let region = vec![
            linea(vec![frag("SABERES Y", 100.0, 100.0, t, 60.0)], 100.0, t),
            linea(vec![frag("PENSAMIENTO", 100.0, 106.0, t, 70.0)], 106.0, t),
            linea(vec![frag("1er", 300.0, 120.0, t, 20.0)], 120.0, t),
            linea(vec![frag("2do", 300.0, 134.0, t, 20.0)], 134.0, t),
        ];
        let reglas = if con_regla {
            vec![
                regla_h(95.0, 90.0, 400.0),
                regla_h(113.0, 90.0, 400.0),
                regla_h(145.0, 90.0, 400.0),
            ]
        } else {
            vec![]
        };
        (region, vec![100.0, 300.0], reglas)
    }

    #[test]
    fn wd_vmerge_sin_regla_de_cierre_fusiona_hacia_abajo() {
        // (v0.47, WD, guarda vMerge, control) Sin regla horizontal
        // entre las filas, la celda de dos líneas se fusiona hacia
        // abajo por las filas vacías de su columna.
        let (region, columnas, reglas) = region_vmerge(false);
        let (_, _, filas) = tabla_de(convertir(&region, &columnas, &reglas, &[]));
        assert_eq!(filas.len(), 3, "filas={:?}", filas);
        assert_eq!(filas[0][0].v_merge, VMerge::Inicio);
        assert_eq!(filas[1][0].v_merge, VMerge::Continuacion);
        assert_eq!(filas[2][0].v_merge, VMerge::Continuacion);
        assert_eq!(texto_celda(&filas[0][0]), "SABERES YPENSAMIENTO");
    }

    #[test]
    fn wd_vmerge_regla_de_cierre_impide_la_fusion() {
        // (v0.47, WD, guarda vMerge) Una regla horizontal dibujada
        // entre las dos filas que cubre el vano de la celda cierra la
        // celda de arriba: la de abajo es otra celda vacía, no su
        // continuación.
        let (region, columnas, reglas) = region_vmerge(true);
        let (_, _, filas) = tabla_de(convertir(&region, &columnas, &reglas, &[]));
        assert_eq!(filas.len(), 2, "filas={:?}", filas);
        assert_eq!(filas[0][0].v_merge, VMerge::Ninguno);
        assert_eq!(filas[1][0].v_merge, VMerge::Ninguno);
        assert_eq!(texto_celda(&filas[0][0]), "SABERES YPENSAMIENTO");
    }

    // ---- W3 v0.51: tabla sin bordes con fotos ----

    /// Dos fotos lado a lado con su pie y su párrafo debajo (la
    /// tabla sin bordes del ejemplo): la primera línea trae los dos
    /// pies en una sola línea ancla y el resto alterna renglones de
    /// cada columna, con el ratio de continuación alto que antes la
    /// hacía pasar por texto corrido a dos columnas.
    fn region_fotos_lado_a_lado() -> (Vec<Linea>, Vec<f32>) {
        let t = 10.0;
        let region = vec![
            linea(
                vec![
                    frag("Figura 2. Atardecer en la playa: el", 60.0, 100.0, t, 138.0),
                    frag("Figura 3. Tronco retorcido en la arena", 265.0, 100.0, t, 210.0),
                ],
                100.0,
                t,
            ),
            linea(vec![frag("sol entre las nubes.", 89.0, 114.0, t, 80.0)], 114.0, t),
            linea(
                vec![frag("La segunda foto se tomó en horizontal: el", 212.0, 118.0, t, 313.0)],
                118.0,
                t,
            ),
            linea(
                vec![frag("La primera foto se tomó en vertical: el", 57.0, 128.0, t, 140.0)],
                128.0,
                t,
            ),
            linea(
                vec![frag("tronco retorcido ocupa la izquierda y el", 212.0, 132.0, t, 297.0)],
                132.0,
                t,
            ),
            linea(
                vec![frag("tronco en primer plano guía la vista", 57.0, 142.0, t, 138.0)],
                142.0,
                t,
            ),
            linea(
                vec![frag("sol bajo se refleja en el mar. El motor", 212.0, 146.0, t, 297.0)],
                146.0,
                t,
            ),
            linea(
                vec![frag("hacia el sol, que se asoma entre las nubes.", 57.0, 156.0, t, 140.0)],
                156.0,
                t,
            ),
            linea(
                vec![frag("El mar y la arena ocupan la mitad baja", 57.0, 170.0, t, 140.0)],
                170.0,
                t,
            ),
            linea(vec![frag("de la imagen.", 57.0, 184.0, t, 60.0)], 184.0, t),
        ];
        (region, vec![60.0, 265.0])
    }

    #[test]
    fn columnas_de_pies_son_tabla_sin_bordes() {
        // (v0.51, W3) Las dos columnas empiezan por un pie de
        // figura: no es texto corrido, es la tabla sin bordes de las
        // fotos. Sin el veto, el ratio de continuación (8/10) la
        // hacía salir como columnas y los pies se entremezclaban.
        let (region, columnas) = region_fotos_lado_a_lado();
        let (anchos, encabezado, filas) =
            tabla_de(convertir(&region, &columnas, &[], &[]));
        assert_eq!(anchos.len(), 2, "anchos={:?}", anchos);
        let enc = encabezado.expect("los dos pies son el encabezado");
        assert!(texto_celda(&enc[0]).starts_with("Figura 2."));
        assert!(texto_celda(&enc[1]).starts_with("Figura 3."));
        assert_eq!(filas.len(), 3, "filas={:?}", filas);
        assert!(texto_celda(&filas[0][0]).starts_with("sol entre"));
        assert!(texto_celda(&filas[0][1]).starts_with("La segunda"));
    }

    #[test]
    fn columnas_de_prosa_siguen_siendo_columnas() {
        // (v0.51, W3, control) La misma forma con prosa (sin pies)
        // sigue siendo texto en columnas: el veto solo dispara
        // cuando TODAS las columnas empiezan por un pie.
        let t = 10.0;
        let region = vec![
            linea(
                vec![
                    frag("El sol se asoma entre las nubes y", 57.0, 100.0, t, 150.0),
                    frag("la arena guarda el calor del día", 212.0, 100.0, t, 200.0),
                ],
                100.0,
                t,
            ),
            linea(vec![frag("tiñe de rojo el horizonte mientras", 57.0, 114.0, t, 160.0)], 114.0, t),
            linea(vec![frag("y el mar devuelve la luz en", 212.0, 118.0, t, 180.0)], 118.0, t),
            linea(vec![frag("las olas rompen con suavidad en", 57.0, 128.0, t, 160.0)], 128.0, t),
            linea(vec![frag("destellos que se pierden en la", 212.0, 132.0, t, 180.0)], 132.0, t),
            linea(vec![frag("la orilla y el viento mueve", 57.0, 142.0, t, 150.0)], 142.0, t),
            linea(vec![frag("orilla sin hacer ruido", 212.0, 146.0, t, 140.0)], 146.0, t),
            linea(vec![frag("las hojas de las palmeras", 57.0, 156.0, t, 150.0)], 156.0, t),
            linea(vec![frag("que bordean la playa desierta", 57.0, 170.0, t, 160.0)], 170.0, t),
        ];
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        match region_a_tabla(
            &region,
            &[57.0, 212.0],
            612.0,
            &[],
            &[],
            &[],
            &degradados,
            None,
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Columnas(c) => {
                assert_eq!(c.len(), 2, "columnas={}", c.len());
            }
            _ => panic!("se esperaban Columnas para la prosa a dos columnas"),
        }
    }
}


#[cfg(test)]
mod pruebas_bandas_v082 {
    use super::*;

    fn frag(texto: &str, x: f32, y: f32, tamano: f32, ancho: f32) -> Fragmento {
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

    fn linea(frags: Vec<Fragmento>, y: f32, tamano: f32) -> Linea {
        let x = frags.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
        Linea {
            fragmentos: frags,
            x,
            y,
            tamano,
            capitular: None,
        }
    }

    /// Página a dos columnas escalonadas: la izquierda empieza
    /// abajo (figura arriba) con rótulos interiores, la derecha
    /// arriba; los inicios de segmento se parten en racimos
    /// débiles, pero las bandas de página son dos.
    fn pagina_escalonada() -> Vec<Linea> {
        let mut lineas = Vec::new();
        for k in 0..14 {
            let y = 100.0 + k as f32 * 12.0;
            // Derecha: cuerpo que continúa la frase.
            let texto = if k % 2 == 0 {
                "la columna derecha sigue el texto sin cerrar"
            } else {
                "y continúa en el renglón siguiente de la banda"
            };
            lineas.push(linea(vec![frag(texto, 317.0, y, 10.0, 236.0)], y, 10.0));
            // Rótulo interior de figura en la banda derecha.
            if k % 3 == 0 {
                lineas.push(linea(
                    vec![frag("rótulo", 430.0, y + 5.0, 5.0, 40.0)],
                    y + 5.0,
                    5.0,
                ));
            }
        }
        for k in 0..14 {
            let y = 300.0 + k as f32 * 12.0;
            let texto = if k % 2 == 0 {
                "la columna izquierda arranca bajo la figura y"
            } else {
                "sigue fluyendo renglón a renglón sin cerrar"
            };
            lineas.push(linea(vec![frag(texto, 58.0, y, 10.0, 236.0)], y, 10.0));
        }
        lineas.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap());
        lineas
    }

    #[test]
    fn bandas_pagina_une_columnas_escalonadas() {
        // (v0.82, R112) Las bandas salen de la página entera y el
        // rescate devuelve dos columnas, no una por racimo débil.
        let lineas = pagina_escalonada();
        let config = Config::default();
        let bandas = bandas_columnas_pagina(&lineas, 612.0, &config);
        assert_eq!(bandas.len(), 2, "bandas={bandas:?}");
        let cols = columnas_por_bandas(&lineas, &bandas, &config)
            .expect("las bandas deben rescatar las columnas");
        assert_eq!(cols.len(), 2);
        // El rótulo interior va en su banda (la derecha).
        assert!(
            cols[1]
                .iter()
                .any(|l| l.fragmentos.iter().any(|f| f.texto == "rótulo")),
            "el rótulo debe caer en la banda derecha"
        );
    }

    #[test]
    fn region_mixta_se_parte_por_banda() {
        // (v0.82, R113) Tabla de letra pequeña en la banda
        // izquierda y cuerpo fluido en la derecha, entrelazados:
        // se parte en dos; si ambas bandas fueran cuerpo, no.
        let bandas = vec![(58.0, 294.0), (317.0, 553.0)];
        let mut region = Vec::new();
        for k in 0..12 {
            let y = 100.0 + k as f32 * 14.0;
            region.push(linea(
                vec![
                    frag("Modelo", 70.0, y, 6.5, 60.0),
                    frag("0.123", 160.0, y, 6.5, 40.0),
                    frag("0.456", 230.0, y, 6.5, 40.0),
                ],
                y,
                6.5,
            ));
            let texto = if k % 2 == 0 {
                "el cuerpo de la derecha sigue la frase sin"
            } else {
                "cerrarla y continúa en el siguiente renglón"
            };
            region.push(linea(
                vec![frag(texto, 317.0, y + 6.0, 10.0, 236.0)],
                y + 6.0,
                10.0,
            ));
        }
        let partes = partir_region_mixta(&region, &bandas, &Config::default())
            .expect("la región mixta debe partirse");
        assert_eq!(partes.len(), 2);
        assert!(partes[0].iter().all(|l| l.x < 300.0));
        assert!(partes[1].iter().all(|l| l.x >= 300.0));
        // Ambas bandas cuerpo: no se parte.
        let escalonada = pagina_escalonada();
        assert!(partir_region_mixta(&escalonada, &bandas, &Config::default()).is_none());
    }
}

#[cfg(test)]
mod pruebas_v092_tablas {
    use super::*;
    use crate::pdf_entrada::{Degradado, ReglaHorizontal, ReglaVertical};

    fn frag(texto: &str, x: f32, y: f32, ancho: f32) -> Fragmento {
        Fragmento {
            texto: texto.to_string(),
            x,
            y,
            tamano: 11.0,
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

    fn linea(frags: Vec<Fragmento>, y: f32) -> Linea {
        let x = frags.first().map(|f| f.x).unwrap_or(0.0);
        Linea {
            fragmentos: frags,
            x,
            y,
            tamano: 11.0,
            capitular: None,
        }
    }

    fn convertir(
        region: &[Linea],
        reglas: &[ReglaHorizontal],
        reglas_v: &[ReglaVertical],
    ) -> Bloque {
        let config = Config::default();
        let mut muestras = Vec::new();
        let degradados: Vec<Degradado> = Vec::new();
        match region_a_tabla(
            region,
            &[110.0, 243.0, 376.0],
            612.0,
            reglas,
            reglas_v,
            &[],
            &degradados,
            None,
            &mut muestras,
            &[],
            &config,
        ) {
            DestinoRegion::Tabla(b) => b,
            _ => panic!("se esperaba Tabla para la región sintética v0.92"),
        }
    }

    fn rh(y: f32, x0: f32, x1: f32) -> ReglaHorizontal {
        ReglaHorizontal {
            y,
            x0,
            x1,
            color: Some((0, 0, 0)),
            grosor_pt: 1.0,
        }
    }

    fn rv(x: f32, y0: f32, y1: f32) -> ReglaVertical {
        ReglaVertical {
            x,
            y0,
            y1,
            color: Some((0, 0, 0)),
            grosor_pt: 1.0,
        }
    }

    /// Rejilla 3 columnas (100/233/366/500) y 3 filas
    /// (100/140/180/220). `sin_v_encabezado`: x sin vertical en la
    /// banda del encabezado (celda combinada). `parcial_180`: la
    /// horizontal de y=180 solo cubre desde x=233 (vMerge).
    fn rejilla(sin_v_encabezado: &[f32], parcial_180: bool) -> (Vec<ReglaHorizontal>, Vec<ReglaVertical>) {
        let mut reglas = vec![rh(100.0, 100.0, 500.0), rh(140.0, 100.0, 500.0)];
        reglas.push(if parcial_180 {
            rh(180.0, 233.0, 500.0)
        } else {
            rh(180.0, 100.0, 500.0)
        });
        reglas.push(rh(220.0, 100.0, 500.0));
        let mut reglas_v = Vec::new();
        for x in [100.0, 233.0, 366.0, 500.0] {
            if sin_v_encabezado.contains(&x) {
                reglas_v.push(rv(x, 140.0, 220.0));
            } else {
                reglas_v.push(rv(x, 100.0, 220.0));
            }
        }
        (reglas, reglas_v)
    }

    fn datos() -> Vec<Linea> {
        vec![
            linea(
                vec![
                    frag("Alfa", 110.0, 165.0, 25.0),
                    frag("10", 243.0, 165.0, 15.0),
                    frag("20", 376.0, 165.0, 15.0),
                ],
                165.0,
            ),
            linea(
                vec![
                    frag("Beta", 110.0, 205.0, 25.0),
                    frag("30", 243.0, 205.0, 15.0),
                    frag("40", 376.0, 205.0, 15.0),
                ],
                205.0,
            ),
        ]
    }

    fn encabezado_normal() -> Linea {
        linea(
            vec![
                frag("Concepto", 110.0, 125.0, 50.0),
                frag("Enero", 243.0, 125.0, 30.0),
                frag("Febrero", 376.0, 125.0, 40.0),
            ],
            125.0,
        )
    }

    #[test]
    fn r141_bordes_medidos_dominantes() {
        // Rejilla azul de 2,25 pt: el dominante medido llega a la
        // tabla en las dos orientaciones (antes: gris fijo).
        let (mut reglas, mut reglas_v) = rejilla(&[], false);
        for r in &mut reglas {
            r.color = Some((0, 0, 255));
            r.grosor_pt = 2.25;
        }
        for r in &mut reglas_v {
            r.color = Some((0, 0, 255));
            r.grosor_pt = 2.25;
        }
        let mut region = vec![encabezado_normal()];
        region.extend(datos());
        match convertir(&region, &reglas, &reglas_v) {
            Bloque::Tabla {
                con_bordes,
                bordes_medidos,
                ..
            } => {
                assert!(con_bordes);
                let m = bordes_medidos.expect("bordes medidos");
                assert_eq!(m.horizontal.unwrap().color, (0, 0, 255));
                assert_eq!(m.horizontal.unwrap().grosor_pt, 2.25);
                assert_eq!(m.vertical.unwrap().color, (0, 0, 255));
            }
            _ => panic!("se esperaba Tabla"),
        }
    }

    #[test]
    fn r141_booktabs_solo_horizontales() {
        // Solo reglas horizontales: borde horizontal medido y
        // vertical none (antes la tabla salía sin ningún borde).
        let (reglas, _) = rejilla(&[], false);
        let mut region = vec![encabezado_normal()];
        region.extend(datos());
        match convertir(&region, &reglas, &[]) {
            Bloque::Tabla {
                con_bordes,
                bordes_medidos,
                ..
            } => {
                assert!(con_bordes, "booktabs con bordes horizontales");
                let m = bordes_medidos.expect("bordes medidos");
                assert!(m.horizontal.is_some());
                assert!(m.vertical.is_none(), "sin verticales dibujadas");
            }
            _ => panic!("se esperaba Tabla"),
        }
    }

    fn region_vmerge(parcial: bool) -> (Vec<Linea>, Vec<ReglaHorizontal>, Vec<ReglaVertical>) {
        let (reglas, reglas_v) = rejilla(&[], parcial);
        let region = vec![
            encabezado_normal(),
            linea(
                vec![
                    frag("Total", 110.0, 165.0, 30.0),
                    frag("10", 243.0, 165.0, 15.0),
                    frag("20", 376.0, 165.0, 15.0),
                ],
                165.0,
            ),
            linea(
                vec![frag("30", 243.0, 205.0, 15.0), frag("40", 376.0, 205.0, 15.0)],
                205.0,
            ),
        ];
        (region, reglas, reglas_v)
    }

    #[test]
    fn r142_vmerge_una_linea_con_regla_parcial() {
        let (region, reglas, reglas_v) = region_vmerge(true);
        match convertir(&region, &reglas, &reglas_v) {
            Bloque::Tabla { filas, .. } => {
                assert_eq!(filas[0][0].v_merge, VMerge::Inicio, "Total de una línea");
                assert_eq!(filas[1][0].v_merge, VMerge::Continuacion);
            }
            _ => panic!("se esperaba Tabla"),
        }
    }

    #[test]
    fn r142_vmerge_cerrada_no_fusiona() {
        // Control: regla completa entre las filas, la vacía es suya.
        let (region, reglas, reglas_v) = region_vmerge(false);
        match convertir(&region, &reglas, &reglas_v) {
            Bloque::Tabla { filas, .. } => {
                assert_eq!(filas[0][0].v_merge, VMerge::Ninguno);
                assert_eq!(filas[1][0].v_merge, VMerge::Ninguno);
            }
            _ => panic!("se esperaba Tabla"),
        }
    }

    #[test]
    fn r142_sin_rejilla_no_inventa_vmerge() {
        // Control: sin reglas dibujadas, la vacía bajo un texto de
        // una línea es solo una celda vacía.
        let (region, _, _) = region_vmerge(true);
        match convertir(&region, &[], &[]) {
            Bloque::Tabla { filas, .. } => {
                assert!(filas
                    .iter()
                    .flatten()
                    .all(|c| c.v_merge == VMerge::Ninguno));
            }
            _ => panic!("se esperaba Tabla"),
        }
    }

    #[test]
    fn r143_gridspan_encabezado_centrado_sin_fantasma() {
        // Encabezado centrado en su celda combinada de dos columnas:
        // 3 columnas (sin fantasma) y gridSpan=2.
        let (reglas, reglas_v) = rejilla(&[233.0], false);
        let mut region = vec![linea(
            vec![
                frag("Encabezado general", 183.0, 125.0, 100.0),
                frag("Valor", 376.0, 125.0, 30.0),
            ],
            125.0,
        )];
        region.extend(datos());
        match convertir(&region, &reglas, &reglas_v) {
            Bloque::Tabla {
                anchos_pt,
                encabezado,
                filas,
                ..
            } => {
                assert_eq!(anchos_pt.len(), 3, "sin columna fantasma: {anchos_pt:?}");
                let enc = encabezado.expect("encabezado");
                assert_eq!(enc.len(), 2);
                assert_eq!(enc[0].grid_span, 2);
                assert!(filas.iter().all(|f| f.len() == 3));
            }
            _ => panic!("se esperaba Tabla"),
        }
    }

    #[test]
    fn r143_gridspan_fila_combinada_sola() {
        // Fila combinada de tres columnas con el texto centrado y
        // sin otra celda: gridSpan=3 dentro de la tabla.
        let (reglas, reglas_v) = rejilla(&[233.0, 366.0], false);
        let mut region = vec![linea(
            vec![frag("Titulo de la tabla", 250.0, 125.0, 100.0)],
            125.0,
        )];
        region.extend(datos());
        match convertir(&region, &reglas, &reglas_v) {
            Bloque::Tabla {
                anchos_pt, filas, ..
            } => {
                assert_eq!(anchos_pt.len(), 3);
                assert_eq!(filas[0].len(), 1, "una celda combinada");
                assert_eq!(filas[0][0].grid_span, 3);
            }
            _ => panic!("se esperaba Tabla"),
        }
    }

    #[test]
    fn r143_control_centrados_en_su_celda_sin_span() {
        // Control: encabezados centrados cada uno en su celda, con
        // todas las verticales: 3 columnas y ningún span.
        let (reglas, reglas_v) = rejilla(&[], false);
        let mut region = vec![linea(
            vec![
                frag("Concepto", 141.0, 125.0, 50.0),
                frag("Enero", 285.0, 125.0, 30.0),
                frag("Febrero", 413.0, 125.0, 40.0),
            ],
            125.0,
        )];
        region.extend(datos());
        match convertir(&region, &reglas, &reglas_v) {
            Bloque::Tabla {
                anchos_pt,
                encabezado,
                ..
            } => {
                assert_eq!(anchos_pt.len(), 3, "sin fantasmas: {anchos_pt:?}");
                let enc = encabezado.expect("encabezado");
                assert_eq!(enc.len(), 3);
                assert!(enc.iter().all(|c| c.grid_span == 1));
            }
            _ => panic!("se esperaba Tabla"),
        }
    }
}
