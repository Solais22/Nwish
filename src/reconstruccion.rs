//! Reconstrucción de la estructura de un documento a partir de los
//! fragmentos extraídos de un PDF: líneas, párrafos, títulos, tablas,
//! listas, imágenes, notas al pie, columnas y texto girado.
//! Toda la lógica de detección es nuestra.

use crate::pdf_entrada::{
    Fragmento, ImagenExtraida, PaginaExtraida,
    ReglaHorizontal, ReglaVertical, TipoAnotacion,
};
use std::collections::HashMap;
use std::collections::HashSet;
use crate::reconstruccion_listas::{EstadoListas, antes_tras_tabla, marcador_de_linea, redondear_espaciado, redondear_espaciado_amplio};
use crate::lineas::{
    Corrida, Linea, VertAlign, agrupar_lineas, color_resaltado,
    marcar_resaltados, marcar_subrayados, racimos,
    segmentos_de_linea,
};
use crate::documento_logico::{
    Bloque, Celda, Comentario, DocumentoSalida, Estilo, Fondo, Medio, ParrafoTexto,
    ParteRepetida, ReporteReconstruccion, VMerge,
};
use crate::config::{Config, ModoSalida};
use crate::reconstruccion_figuras::{anclar_a_parrafo, buscar_pie_anclada, cajas_fondos_anclados, es_pie_figura, fondos_detras, quitar_fondos_duplicados_de_tabla, anclar_rotulos_diagrama, recoger_etiquetas_en_dibujos, recoger_figuras_en_columna, recoger_nombres_en_cajas, recoger_texto_en_formas, unir_figura_con_pie, unir_pie_partido};
pub(crate) use crate::reconstruccion_parrafos::guion_final_partido;
use crate::reconstruccion_parrafos::{
    fusionar_fragmentos, lineas_a_parrafos, oscurecer_corridas_sobre_fondo_resultante,
    oscurecer_texto_claro_sin_fondo, rgb_de_hex,
};
use crate::reconstruccion_parrafos::{nivel_titulo_por_tamano, tamano_cuerpo_pagina};
pub use crate::reconstruccion_tablas::tomar_rechazos_columnas;
use crate::reconstruccion_tablas::{DestinoRegion, bandas_columnas_pagina, es_parrafo_tramo, partir_region_mixta, hueco_entre_columnas, reapertura_tras_figura, region_a_tabla, todas_columnas_con_flujo};
use crate::reconstruccion_orden::{dividir_columnas, procesar_pie, reconstruir_rotados, tabla_en_rotados};
use crate::reconstruccion_figuras::{ClaseImagen, alineacion_imagen, bandas_imagenes, bloques_para_banda, clasificar_imagen, es_folio_pagina, es_marca_produccion, fusionar_forma_en_banda, medir_margenes, topes_por_membrete};
use crate::reconstruccion_tablas::{bloque_dibujo, detectar_cuadros_texto, rect_pintado_dibujo, rect_pintado_imagen, y_cuerpo_max_pagina};
pub use crate::reconstruccion_paginas::paginas_expandidas;
use crate::reconstruccion_paginas::{expandir_imposiciones, expandir_pliegos, recortar_cropbox};
// (v0.41) Este grupo vive ahora en `crate::reconstruccion_listas`.

// (v0.41) Este grupo vive ahora en `crate::reconstruccion_figuras`.

/// Página de capítulo (v0.35): una página que abre con una banda de
/// color a sangre y un título montado sobre el borde inferior de la
/// banda, con el cuerpo en columna angosta centrada. Se detecta por
/// la geometría medida del PDF, no por el contenido:
/// - la página trae una banda (Bloque::Forma anclada, rectángulo de
///   color a lo ancho, detrás del texto);
/// - el primer título después de la banda tiene su baseline a menos
///   de 12 pt por debajo del borde inferior de la banda;
/// - el cuerpo (fragmentos de tamaño de cuerpo bajo la banda) forma
///   una columna más angosta que el ancho útil (su borde izquierdo
///   está al menos 40 pt a la derecha del margen izquierdo).
/// Ajustes, todos medidos:
/// - un Espaciador antes del título para que su baseline caiga en su
///   y medida (el espaciado antes se ignora tras un salto de página;
///   el espaciador, que es contenido real, no);
/// - sangría izquierda en el título y en los párrafos del cuerpo con
///   el borde izquierdo medido de la columna (la columna angosta
///   centrada del original).
/// Devuelve 1 si la página se ajustó, 0 si no era página de capítulo.
/// Desplazamiento que LibreOffice/Word añade entre el margen superior
/// y la baseline del título en una página de capítulo (v0.38,
/// calibrado a mano en el Cosmos, caps. 1/2/47, en LibreOffice): el
/// encabezado empuja el cuerpo hacia abajo (su distancia, 36 pt, queda
/// por debajo del margen superior, 33.5 pt, así que el cuerpo baja lo
/// que el encabezado invade) y la caja de renglón del título no pone
/// la baseline justo a 0.9 × tamaño. Con él, los tres capítulos caen
/// a menos de 4 pt del borde de la banda (antes caían 71/69/78 pt
/// fuera: 45 pt eran el autor, que la fórmula vieja no contaba, y el
/// resto este desplazamiento).

/// Desplazamiento LO para el espaciador de este pase (v0.40):
/// el de capítulo (29 pt) está calibrado en páginas de capítulo,
/// cuyo encabezado empuja el cuerpo más; en páginas normales el
/// desplazamiento medido en LO (Cosmos pp. 74/85: el cuerpo caía
/// 13.2/11.7 pt alto con 29) es ~16.5 pt. Solo se usa en
/// anclar_lado_a_lado; los títulos de capítulo siguen con 29.

/// Altura que ocupan en Word los bloques que van antes del título en
/// la página del capítulo (v0.38): el portador de la banda (1 pt) y el
/// autor (su interlineado por renglón + su espacio después). La
/// fórmula vieja suponía que arriba del título solo había el portador
/// (1 pt) y por eso el título caía ~45 pt bajo en LibreOffice: el
/// autor mide 15.45 pt de renglón + 30 pt de después y nadie lo
/// restaba.
/// Número de renglones que un párrafo va a ocupar en Word (v0.38):
/// se estima por su ancho de texto, no por los renglones que trae el
/// PDF. El PDF y Word parten el texto distinto (la fuente sustituta
/// es más angosta): el autor del cap. 1 del Cosmos ocupa 2 renglones
/// en el PDF pero 1 en Word, y contar los 2 del PDF dejaba el título
/// 18 pt por encima de la banda. El ancho del texto se mide con los
/// fragmentos del PDF (su ancho es el real de los glifos) sumando por
/// renglón visual (x1 - x0 de cada renglón, que incluye los espacios);
/// el ancho disponible es el efectivo menos la sangría que el párrafo
/// trae en el PDF (su x inicial menos el margen izquierdo). Si no hay
/// fragmentos en su rango, se devuelve None y quien llama usa el vano
/// del PDF.
fn renglones_en_word(
    pagina: &crate::pdf_entrada::PaginaExtraida,
    y_inicio: f32,
    y_fin: f32,
    margenes: (f32, f32, f32, f32),
) -> Option<usize> {
    // Fragmentos del párrafo: baseline dentro de su vano (±1 pt).
    let frags: Vec<&crate::pdf_entrada::Fragmento> = pagina
        .fragmentos
        .iter()
        .filter(|f| f.y >= y_inicio - 1.0 && f.y <= y_fin + 1.0)
        .collect();
    if frags.is_empty() {
        return None;
    }
    // Renglones visuales: agrupa por baseline (tolerancia 1.5 pt).
    let mut lineas: Vec<(f32, f32, f32)> = vec![]; // (y, x0, x1)
    for f in &frags {
        let x1 = f.x + f.ancho;
        if let Some(l) = lineas.iter_mut().find(|(y, _, _)| (f.y - *y).abs() <= 1.5) {
            l.1 = l.1.min(f.x);
            l.2 = l.2.max(x1);
        } else {
            lineas.push((f.y, f.x, x1));
        }
    }
    if lineas.is_empty() {
        return None;
    }
    let ancho_texto: f32 = lineas.iter().map(|(_, x0, x1)| x1 - x0).sum();
    // La x inicial del primer renglón es la sangría del párrafo.
    let x0_primero = lineas
        .iter()
        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(_, x0, _)| *x0)
        .unwrap_or(margenes.3);
    let disponible =
        (pagina.ancho_pt - margenes.1 - x0_primero).max(20.0);
    Some((ancho_texto / disponible).ceil().max(1.0) as usize)
}

/// Altura de flujo de una tabla (v0.55): suma de sus filas
/// (renglones × 1,2× tamaño + relleno vertical por fila). La misma
/// aproximación que `espaciado_alrededor_imagenes` usa para el fondo
/// de una tabla. Antes las tablas contaban 0 en
/// `altura_bloques_anteriores` y el espaciador que sigue (título,
/// pie) se pasaba de alto por la altura entera de la tabla: en el
/// Chromium, dos tablas encima del pie «prompt 11» inflaban su
/// espaciador a 290,9 pt y lo mandaban a la página siguiente.
fn altura_tabla_flujo(medidas_fila: &[(f32, u32, f32)], relleno_vertical_pt: f32) -> f32 {
    medidas_fila
        .iter()
        .map(|(_, n_base, tam)| {
            (*n_base as f32).max(1.0) * 1.2 * tam.max(6.0) + relleno_vertical_pt
        })
        .sum()
}

/// Fondo (y inferior) de un bloque en coordenadas de página (v0.55):
/// dónde termina su contenido. None = el bloque no ocupa sitio
/// (marcador, cambio de sección o de columnas, salto) y no cuenta
/// para el fondo de la página.
fn fondo_bloque(b: &Bloque, y: f32) -> Option<f32> {
    match b {
        Bloque::Parrafo { fin, .. } => Some(if fin.0 > 0.0 {
            fin.0 + 0.3 * fin.1.max(6.0)
        } else {
            y
        }),
        Bloque::Tabla {
            medidas_fila,
            relleno_vertical_pt,
            ..
        } => Some(y + altura_tabla_flujo(medidas_fila, *relleno_vertical_pt)),
        Bloque::Imagen { alto_pt, .. }
        | Bloque::Forma { alto_pt, .. }
        | Bloque::Dibujo { alto_pt, .. }
        | Bloque::ImagenAnclada { alto_pt, .. } => Some(y + *alto_pt),
        Bloque::FilaImagenes { imagenes, .. } => Some(
            y + imagenes
                .iter()
                .map(|el| el.alto_pt())
                .fold(0.0f32, f32::max),
        ),
        // Cuadro de texto: su caja sí ocupa sitio. Si es relativo a
        // su portador (ancla_parrafo, v0.53), su y_pt es el
        // desplazamiento desde su propia y — un cuadro es siempre su
        // propia racha — así que el fondo es y + dy + alto; si es
        // absoluto, su y_pt ya es la coordenada de página.
        Bloque::CuadroTexto {
            y_pt,
            alto_pt,
            ancla_parrafo,
            ..
        } => Some(if *ancla_parrafo {
            y + *y_pt + *alto_pt
        } else {
            *y_pt + *alto_pt
        }),
        Bloque::Espaciador { alto_pt } => Some(y + *alto_pt),
        _ => None,
    }
}

/// ¿El fin de página del PDF fuerza una página nueva en Word?
/// (v0.55, REGLA 1) Solo cuando la página termina con el resto en
/// blanco (más de 80 pt vacíos abajo: el autor cerró la página — fin
/// de capítulo, fin de diapositiva) o cuando termina en tabla (el
/// padrón: cada página es una tabla y el salto mantiene cada página
/// del PDF en su propia página de Word). Si la página se llena hasta
/// abajo, el texto solo fluye y Word pagina solo: el salto forzado
/// desperdiciaba el resto de la página cada vez que el contenido se
/// derramaba (el Chromium perdía 7 páginas por esto). El umbral 80 pt
/// es el de la heurística anterior a v0.8. (v0.55b) La primera versión
/// de la regla pedía además que el último bloque fuera un párrafo de
/// texto; el Chromium no quitó ningún salto porque sus páginas
/// terminan en el pie, que es un cuadro de texto, no un párrafo: el
/// fondo de un cuadro se mide con su y y su alto (ver `fondo_bloque`)
/// y el salto se quita igual cuando la página está llena.
/// (v0.56) `fondo_repetido` es el fondo (y + tamaño) del
/// encabezado/pie repetido de esta página, si lo hay: ese bloque
/// también es contenido de la página (vive en la parte header/footer
/// del Word) y su fondo cuenta para medir el hueco de abajo. Sin
/// esto, al suprimir el pie del cuerpo la página parecía vacía abajo
/// y el salto forzado volvía (el Chromium ganaba 4 páginas por 10
/// saltos). 0.0 = la página no trae bloque repetido.
/// ¿Es esta página una lámina de diagrama? (v0.72 R58, ampliada
/// en v0.74 R67 con la métrica renderizada R63.)
///
/// Qué pasa, por qué pasa: el contenido de una lámina va anclado
/// en coordenadas de página y el flujo de Word no reproduce su
/// altura; si la página no cierra con salto, los portadores de la
/// página siguiente caen en la anterior y todo el diagrama se
/// corre una página al repaginar. La señal original (≥8 cajas
/// con su nombre dentro y pocos párrafos) no veía las láminas de
/// cadenas: nombres unidos por flechas en el flujo o en una
/// rejilla, con pocas cajas con nombre. Señales, todas con pocos
/// párrafos de texto (≤12; una página de prosa no entra):
/// - ≥8 cajas con nombre (R58);
/// - ≥3 cajas con nombre entre ≥15 formas (diagrama con parte de
///   los nombres fuera de su caja);
/// - ≥1 caja con nombre, ≥1 tabla (la rejilla) y ≥3 flechas en
///   el texto de flujo (cadena de rótulos).
fn pagina_de_diagrama(
    cajas_con_nombre: usize,
    parrafos_texto: usize,
    formas_total: usize,
    tablas_total: usize,
    flechas: usize,
) -> bool {
    if parrafos_texto > 12 {
        return false;
    }
    cajas_con_nombre >= 8
        || (cajas_con_nombre >= 3 && formas_total >= 15)
        || (cajas_con_nombre >= 1 && tablas_total >= 1 && flechas >= 3)
}

/// Señal de lámina de diagrama sobre los bloques de una página
/// (cuenta cajas con nombre, párrafos, formas, tablas y flechas y
/// aplica `pagina_de_diagrama`). La usan el cierre con salto
/// (R58/R67) y el anclaje a página del diagrama (v0.76, R76).
fn es_pagina_diagrama_bloques(bloques_pagina: &[(Bloque, f32)]) -> bool {
    let cajas_con_nombre = bloques_pagina
        .iter()
        .filter(|(b, _)| {
            matches!(b, Bloque::Forma { texto_dentro, .. } if !texto_dentro.is_empty())
        })
        .count();
    let parrafos_texto = bloques_pagina
        .iter()
        .filter(|(b, _)| match b {
            Bloque::Parrafo { corridas, .. } => {
                corridas.iter().any(|c| !c.texto.trim().is_empty())
            }
            _ => false,
        })
        .count();
    let formas_total = bloques_pagina
        .iter()
        .filter(|(b, _)| matches!(b, Bloque::Forma { .. }))
        .count();
    let tablas_total = bloques_pagina
        .iter()
        .filter(|(b, _)| matches!(b, Bloque::Tabla { .. }))
        .count();
    let flechas = bloques_pagina
        .iter()
        .map(|(b, _)| match b {
            Bloque::Parrafo { corridas, .. } => corridas
                .iter()
                .map(|c| c.texto.chars().filter(|ch| *ch == '→' || *ch == '↓').count())
                .sum::<usize>(),
            _ => 0,
        })
        .sum::<usize>();
    pagina_de_diagrama(
        cajas_con_nombre,
        parrafos_texto,
        formas_total,
        tablas_total,
        flechas,
    )
}

fn salto_pagina_necesario(
    bloques_pagina: &[(Bloque, f32)],
    alto_pagina_pt: f32,
    margen_abajo_pt: f32,
    fondo_repetido: f32,
) -> bool {
    let mut ultimo_es_tabla = false;
    let mut hay_contenido = false;
    let mut fondo: f32 = 0.0;
    for (b, y) in bloques_pagina {
        match b {
            Bloque::Marcador { .. }
            | Bloque::CambioSeccion { .. }
            | Bloque::CambioColumnas { .. }
            | Bloque::SaltoPagina => continue,
            Bloque::Tabla { .. } => ultimo_es_tabla = true,
            _ => ultimo_es_tabla = false,
        }
        hay_contenido = true;
        if let Some(f) = fondo_bloque(b, *y) {
            fondo = fondo.max(f);
        }
    }
    if !hay_contenido || ultimo_es_tabla {
        return true;
    }
    let hueco_abajo = (alto_pagina_pt - margen_abajo_pt) - fondo.max(fondo_repetido);
    hueco_abajo > 80.0
}

fn altura_bloques_anteriores(
    bloques: &[(Bloque, f32)],
    idx_titulo: usize,
    pagina: &crate::pdf_entrada::PaginaExtraida,
    margenes: (f32, f32, f32, f32),
    paso_cuerpo: f32,
    despues_cuerpo_pt: f32,
) -> f32 {
    let mut alto = 0.0;
    for (b, y) in &bloques[..idx_titulo] {
        alto += match b {
            Bloque::Espaciador { alto_pt } => *alto_pt,
            // Portador de una forma anclada (la banda): el escritor
            // lo emite como párrafo vacío de 1 pt.
            Bloque::Forma { anclado, .. } if *anclado => 1.0,
            // Portador de una foto anclada (v0.40): igual, 1 pt.
            Bloque::ImagenAnclada { .. } => 1.0,
            // Portador de un cuadro de texto anclado (v0.40): igual,
            // 1 pt (medido en LO: un portador cuesta ~1.9 pt tenga
            // 1, 2 o 3 anclajes).
            Bloque::CuadroTexto { .. } => 1.0,
            // Imagen o forma en línea: su altura es su hueco en el flujo.
            Bloque::Imagen { alto_pt, .. } => *alto_pt,
            Bloque::Forma { alto_pt, .. } => *alto_pt,
            // (v0.55, R3) Tabla: su altura de flujo (antes contaba 0
            // y el espaciador siguiente se pasaba por la altura
            // entera de la tabla).
            Bloque::Tabla {
                medidas_fila,
                relleno_vertical_pt,
                ..
            } => altura_tabla_flujo(medidas_fila, *relleno_vertical_pt),
            // (v0.55, R3) Fila de imágenes: su altura de flujo es la
            // de su imagen más alta (como en
            // `espaciado_alrededor_imagenes`).
            Bloque::FilaImagenes { imagenes, .. } => imagenes
                .iter()
                .map(|el| el.alto_pt())
                .fold(0.0f32, f32::max),
            // (v0.55, R3) Dibujo: anclado es un portador de 1 pt
            // (como la imagen anclada); en línea ocupa su alto.
            Bloque::Dibujo {
                anclado, alto_pt, ..
            } => {
                if *anclado {
                    1.0
                } else {
                    *alto_pt
                }
            }
            Bloque::Parrafo {
                fin,
                paso_linea_pt,
                espacio_despues_pt,
                espacio_antes_pt,
                ..
            } => {
                let paso = if *paso_linea_pt > 0.0 {
                    *paso_linea_pt
                } else {
                    fin.1.max(6.0) * paso_cuerpo.max(1.0)
                };
                let despues = if *espacio_despues_pt >= 0.0 {
                    *espacio_despues_pt
                } else if despues_cuerpo_pt >= 0.0 {
                    // (v0.55, R2b) El escritor pone 0 al párrafo sin
                    // medir cuando existe mediana.
                    0.0
                } else {
                    6.0
                };
                let antes = if *espacio_antes_pt > 0.0 {
                    *espacio_antes_pt
                } else {
                    0.0
                };
                // Renglones en Word (por ancho de texto), no en el
                // PDF: si no se pueden estimar, el vano del PDF.
                let n = renglones_en_word(pagina, *y, fin.0, margenes)
                    .unwrap_or_else(|| {
                        ((fin.0 - *y) / paso.max(1.0)).round() as usize + 1
                    })
                    .max(1);
                n as f32 * paso + despues + antes
            }
            _ => 0.0,
        };
    }
    alto
}

/// Rectángulos de columna del cuerpo de una página (v0.41, punto
/// 6): los intervalos x de los fragmentos de cuerpo
/// (`intervalos`, (x0, x1, y)) fusionados en bandas (tolerancia
/// 2 pt). Solo se devuelven las bandas con apoyo fuerte: al menos 8
/// baselines distintas (tolerancia 2 pt) y vano vertical de al menos
/// 80 pt. El folio (una baseline) y los pies de figura (pocas líneas,
/// vano corto) no llegan a columna: una banda débil no es el cuerpo.
/// Con dos o más bandas fuertes el cuerpo es multicolumna de verdad
/// (Cosmos cap. 47, p. 200: [230,390] y [407,567], 21 y 23 baselines,
/// vano 270 y 293 pt); con una sola, el cuerpo es de una columna y
/// una segunda banda débil es el falso positivo por pies de figura
/// que `ajustar_pagina_capitulo` aplana como antes.
fn bandas_columna_cuerpo(intervalos: &[(f32, f32, f32)]) -> Vec<(f32, f32)> {
    if intervalos.is_empty() {
        return Vec::new();
    }
    let mut ord: Vec<(f32, f32, f32)> = intervalos.to_vec();
    ord.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
    });
    // Bandas fusionadas: (x0, x1, ys).
    let mut bandas: Vec<(f32, f32, Vec<f32>)> = Vec::new();
    for (x0, x1, y) in ord {
        match bandas.last_mut() {
            Some((_, fin, ys)) if x0 <= *fin + 2.0 => {
                *fin = fin.max(x1);
                ys.push(y);
            }
            _ => bandas.push((x0, x1, vec![y])),
        }
    }
    let mut fuertes = Vec::new();
    for (x0, x1, mut ys) in bandas {
        ys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut baselines = 0usize;
        let mut ultima: Option<f32> = None;
        for y in &ys {
            if ultima.map_or(true, |u| *y - u > 2.0) {
                baselines += 1;
                ultima = Some(*y);
            }
        }
        let vano = ys.last().copied().unwrap_or(0.0) - ys.first().copied().unwrap_or(0.0);
        if baselines >= 8 && vano >= 80.0 {
            fuertes.push((x0, x1));
        }
    }
    fuertes
}

fn ajustar_pagina_capitulo(
    bloques: &mut Vec<(Bloque, f32)>,
    pagina: &crate::pdf_entrada::PaginaExtraida,
    margenes: (f32, f32, f32, f32),
    paso_cuerpo: f32,
    despues_cuerpo_pt: f32,
    config: &Config,
) -> usize {
    // 1. La banda: primera Forma anclada y detrás del texto.
    // (v0.40) Si no hay banda, en páginas con CropBox el borde del
    // CropBox hace de borde virtual de banda: la banda de capítulo
    // queda entera por encima de lo visible (en el Cosmos llega
    // hasta y≈176 y lo visible empieza en y=180) y el recorte la
    // quita, pero el título sigue con su baseline a menos de 12 pt
    // de ese borde y el cuerpo sigue en columna angosta. Sin
    // CropBox no hay borde virtual: la página se detectaba solo
    // por su banda y nada cambia.
    let (idx_banda, borde_banda) = match bloques.iter().position(|(b, _)| {
        matches!(b, Bloque::Forma { anclado: true, detras: true, .. })
    }) {
        Some(idx) => {
            let (banda_y, banda_alto) = match &bloques[idx].0 {
                Bloque::Forma { y_pt, alto_pt, .. } => (*y_pt, *alto_pt),
                _ => return 0,
            };
            (Some(idx), banda_y + banda_alto)
        }
        None => {
            let Some((_, cy0, _, _)) = pagina.cropbox else {
                return 0;
            };
            (None, cy0)
        }
    };
    // 2. El título: primer párrafo con estilo de título tras la
    // banda, con su baseline cerca del borde inferior de la banda.
    let desde = idx_banda.map(|i| i + 1).unwrap_or(0);
    let idx_titulo = bloques
        .iter()
        .enumerate()
        .skip(desde)
        .find_map(|(i, (b, _))| match b {
            Bloque::Parrafo { estilo, fin, .. } if *estilo != Estilo::Normal => {
                let (base_y, _) = *fin;
                if (base_y - borde_banda).abs() <= 12.0 {
                    Some(i)
                } else {
                    None
                }
            }
            _ => None,
        });
    let Some(idx_titulo) = idx_titulo else {
        return 0;
    };
    let (titulo_y, titulo_tam, estilo_titulo) = match &bloques[idx_titulo].0 {
        Bloque::Parrafo { fin, estilo, .. } => (fin.0, fin.1, *estilo),
        _ => return 0,
    };
    // 3. Espaciador antes del título (v0.38): va ANTES del chequeo de
    // columna y no depende de él. La fórmula vieja lo ponía tras el
    // chequeo y 23 de las 52 páginas de capítulo del Cosmos (las de
    // cuerpo a dos columnas, como el cap. 2) se quedaban sin
    // espaciador ni sangría: el título caía dentro de la banda.
    // La baseline del título debe caer en su y medida. La baseline
    // está a ~0.9 × tamaño bajo la parte superior del párrafo
    // (ascendente de la fuente sustituta); arriba van el margen
    // superior de la sección, el espacio antes del estilo del título
    // (Heading1 12 pt, Heading2 10 pt, Heading3 8 pt — es el que
    // escribe el .docx y el párrafo no lo anula), la altura real de
    // los bloques que van antes del título en esta página (portador
    // de la banda + autor) y el desplazamiento que LibreOffice/Word
    // añade (`Config::desplazamiento_lo_pt`).
    let antes_estilo = match estilo_titulo {
        Estilo::Titulo1 => 12.0,
        Estilo::Titulo2 => 10.0,
        Estilo::Titulo3 => 8.0,
        _ => 0.0,
    };
    // El título no lleva espacio antes del post-pase (lo duplicaría
    // con el espaciador: el espaciador ya lo pone en su sitio y el
    // espacio antes sí se aplica en mitad de página).
    if let Bloque::Parrafo {
        espacio_antes_pt, ..
    } = &mut bloques[idx_titulo].0
    {
        *espacio_antes_pt = 0.0;
    }
    let altura_arriba = altura_bloques_anteriores(
        bloques,
        idx_titulo,
        pagina,
        margenes,
        paso_cuerpo,
        despues_cuerpo_pt,
    );
    let alto_espaciador = (titulo_y
        - 0.9 * titulo_tam
        - antes_estilo
        - margenes.0
        - altura_arriba
        - config.desplazamiento_lo_pt)
        .clamp(0.0, 400.0);
    bloques.insert(
        idx_titulo,
        (
            Bloque::Espaciador {
                alto_pt: alto_espaciador,
            },
            borde_banda,
        ),
    );
    // 4. La columna del cuerpo: fragmentos de tamaño de cuerpo bajo
    // la banda. El folio (abajo a la derecha) entra en el rango pero
    // su x1 coincide con el borde derecho del cuerpo, así que no
    // distorsiona los bordes. Si el cuerpo NO es una columna angosta
    // (ocupa todo el ancho, como el cap. 2), la página ya quedó
    // ajustada con el espaciador y se devuelve 1: la sangría, el
    // arreglo de columnas y el cierre a 1 columna solo valen para
    // el cuerpo angosto.
    let mut x0_col = f32::INFINITY;
    let mut x1_col = f32::NEG_INFINITY;
    // (v0.41, punto 6) Intervalos x de los fragmentos de cuerpo para
    // medir sus bandas de columna (ver bandas_columna_cuerpo).
    let mut intervalos_cuerpo: Vec<(f32, f32, f32)> = Vec::new();
    for f in &pagina.fragmentos {
        if f.y > borde_banda + 20.0 && (8.0..=14.0).contains(&f.tamano) {
            x0_col = x0_col.min(f.x);
            x1_col = x1_col.max(f.x + f.ancho);
            intervalos_cuerpo.push((f.x, f.x + f.ancho, f.y));
        }
    }
    if !x0_col.is_finite() || !x1_col.is_finite() {
        return 1;
    }
    let sangria = x0_col - margenes.3;
    let ancho_columna = x1_col - x0_col;
    if sangria < 40.0 || ancho_columna > 0.75 * pagina.ancho_efectivo() {
        return 1;
    }
    // (v0.41, punto 6) El cuerpo es multicolumna de verdad si sus
    // fragmentos forman 2+ bandas fuertes (ver
    // bandas_columna_cuerpo): la detección de columnas vuelve a
    // dispararse por zona de cuerpo después del título a todo lo
    // ancho, y un cambio de sección en el título no resetea las
    // columnas del cuerpo que sigue. Con una sola banda fuerte el
    // cuerpo es de una columna y se mantiene el arreglo anterior
    // (sangría a todo y {2} de texto aplanado).
    let bandas_cuerpo = bandas_columna_cuerpo(&intervalos_cuerpo);
    let cuerpo_multicolumna = bandas_cuerpo.len() >= 2;
    // Párrafos dentro de una región de columnas de texto (entre un
    // CambioColumnas{num≥2} cuyo bloque siguiente es un párrafo y su
    // cierre {1}): si el cuerpo es multicolumna, esos párrafos van
    // dentro de la sección de columnas y la sangría de capítulo no
    // se les aplica (dentro de una columna de ~245 pt, una sangría
    // de ~177 pt dejaría ~68 pt de texto). Los {2} de figura en
    // columna lateral (siguiente bloque: imagen) no cuentan.
    let mut en_region_columnas = vec![false; bloques.len()];
    if cuerpo_multicolumna {
        let mut i = 0usize;
        while i < bloques.len() {
            let abre_texto = matches!(&bloques[i].0, Bloque::CambioColumnas { num, minimo, .. } if *num >= 2 && !*minimo)
                && bloques
                    .get(i + 1)
                    .map(|(b, _)| matches!(b, Bloque::Parrafo { .. }))
                    .unwrap_or(false);
            if abre_texto {
                let mut j = i + 1;
                while j < bloques.len() {
                    match &bloques[j].0 {
                        Bloque::CambioColumnas { num: 1, .. } => break,
                        Bloque::Parrafo { .. } => en_region_columnas[j] = true,
                        _ => {}
                    }
                    j += 1;
                }
                i = j;
            } else {
                i += 1;
            }
        }
    }
    // 5. Sangría izquierda en el título y en los párrafos del cuerpo
    // de esta página (solo si no traen ya una: la de la columna
    // lateral manda sobre esta). (v0.41, punto 6) Los párrafos de
    // una región de columnas del cuerpo no llevan la sangría: van
    // dentro de su sección de columnas. (v0.45, WC) Un párrafo
    // centrado no lleva esta sangría: estrechar su caja por la
    // izquierda desplaza su centro renderizado (el título centrado
    // del padrón salía con sangría fija en vez de centrado).
    for (idx, (b, _)) in bloques.iter_mut().enumerate() {
        if let Bloque::Parrafo {
            sangria_izquierda_pt,
            centrado,
            ..
        } = b
        {
            if sangria_izquierda_pt.is_none() && !*centrado && !en_region_columnas[idx] {
                *sangria_izquierda_pt = Some(sangria);
            }
        }
    }
    // 6. La página del capítulo es de una sola columna, pero su
    // cuerpo se clasifica a veces a 2 columnas (los pies de figura
    // de la derecha forman una segunda «columna» para el detector):
    // el cuerpo saldría a 2 columnas estrechas (~68 pt por la
    // sangría de capítulo) y el libro se derrama en páginas. Todo
    // `{2}` de región de texto de esta página pasa a `{1}`: el
    // bloque siguiente es un párrafo (el cuerpo). Los `{2}` de
    // figura en columna lateral se dejan: el bloque siguiente es
    // la imagen (recoger_figuras_en_columna inserta el cambio
    // justo antes de ella) y ese par sí necesita 2 columnas.
    // El `{1}` de cierre de la región se conserva: con el cambio
    // ya no abre nada y cierra la región a 1 columna.
    // (v0.41, punto 6) EXCEPTO cuando el cuerpo es multicolumna de
    // verdad (bandas fuertes medidas en el paso 4): entonces el
    // `{2}` es la sección de 2 columnas del cuerpo — la que el
    // detector abrió tras el título — y se conserva, con su hueco
    // medido entre columnas; aplanarlo era el defecto del cap. 47
    // (cuerpo a 2 columnas en el PDF, a 1 en el Word). Sin bandas
    // fuertes el aplanado sigue como antes.
    for i in 0..bloques.len() {
        let es_apertura_texto = match &bloques[i].0 {
            Bloque::CambioColumnas {
                num, minimo, ..
            } if *num == 2 && !*minimo => bloques
                .get(i + 1)
                .map(|(b, _)| matches!(b, Bloque::Parrafo { .. }))
                .unwrap_or(false),
            _ => false,
        };
        if es_apertura_texto && !cuerpo_multicolumna {
            if let Bloque::CambioColumnas { num, .. } = &mut bloques[i].0 {
                *num = 1;
            }
        }
    }
    // 7. La página del capítulo es de una sola columna (su cuerpo es
    // una columna angosta): se cierra la sección a 1 columna al final
    // de sus bloques. El sectPr describe la sección que TERMINA en
    // ese párrafo — comprobado con un .docx mínimo en LibreOffice
    // (v0.35): el patrón {2}…{1} de v0.31 está invertido — lo que va
    // entre {2} y {1} sale a 1 columna y lo anterior a 2. Sin este
    // cierre, la página del capítulo hereda la sección a 2 columnas
    // de la región siguiente (el título se parte en varias líneas y
    // el final del cuerpo se derrama en la segunda columna, sobre la
    // banda). El cierre solo afecta a esta página: la región
    // siguiente conserva su propio {2}…{1}.
    let y_cierre = bloques
        .iter()
        .map(|(_, y)| *y)
        .fold(f32::NEG_INFINITY, f32::max);
    bloques.push((
        Bloque::CambioColumnas {
            num: 1,
            espacio_pt: 18.0,
            ancho_pt: pagina.ancho_efectivo(),
            alto_pt: pagina.alto_efectivo(),
            minimo: true,
        },
        if y_cierre.is_finite() {
            y_cierre + 0.5
        } else {
            0.0
        },
    ));
    1
}

/// Sangría izquierda medida en una página de panel impuesto
/// (v0.47, WC): la portada del Cosmos (y cualquier pliego partido)
/// es contenido posicional — foto, bandas y texto en su sitio —
/// pero el texto salía en flujo desde el margen: el título, los
/// autores y el CSIC a x=2,1 pt (original x≈153,8) y el cuerpo de la
/// contraportada a x=2,1 pt (original x≈61,1).
/// REGLA GENERAL (una frase): en una página de panel impuesto, un
/// párrafo no centrado, sin lista y sin sangría, cuyas líneas
/// comparten un mismo borde izquierdo a ≥40 pt del margen, lleva ese
/// borde como sangría izquierda medida (x0 − margen). Es la x del
/// PDF, no un centrado: el título no centra en el área (su centro
/// está a 65,8 pt del centro) ni en su mitad, así que el centrado no
/// lo recoge y la sangría es la única vía.
/// Solo en modo fiel y solo en paneles impuestos: en páginas
/// normales el flujo manda y una sangría inventada las rompería.
/// Los márgenes son los de la sección del panel (2 pt, no los del
/// documento: el `CambioSeccion` de un panel los fija en 2 pt,
/// v0.33), así que la sangría se mide contra 2 pt.
/// NO lleva espaciador vertical: el bloque de portada no está
/// desplazado, está expandido (la «COLECCIÓN» 31 pt alta y el CSIC
/// en su sitio: un espaciador que bajara la primera empujaría el
/// CSIC 30 pt bajo su caja; ver residual en el informe). Devuelve
/// el nº de párrafos con sangría.
/// Empuje vertical de la cabecera de sección en LibreOffice (v0.48,
/// W3, medido en exact1.docx a 0,01 pt): la cabecera (párrafo 12 pt
/// Carlito 14,65 + after 6 pt) desplaza el cuerpo 20,65 pt. Es común
/// a los dos paneles de la portada (misma cabecera de sección).
const EMPUJE_CABECERA_PT: f32 = 20.65;

/// Margen superior de la sección del panel (v0.33): 2 pt, como el
/// izquierdo.
const MARGEN_PANEL_PT: f32 = 2.0;

/// Altura de flujo de una imagen en línea en LibreOffice (v0.49, W3):
/// la línea que hospeda la imagen NO crece con su altura (22,5 pt):
/// la imagen desborda la caja de línea y el flujo solo avanza ~7,5 pt
/// (descompuesto de la v0.48: hueco COORD→CSIC 69,66 pt con after 30,
/// before 15, after 12 y L_CSIC 4,92). Estimación a confirmar en el
/// render; si el CSIC queda desplazado, se ajusta una vez.
const LINEA_IMAGEN_PANEL_PT: f32 = 7.5;

/// ¿Es este bloque un portador anclado y va detrás del texto? (v0.49,
/// W3) Espejo de `detras_portador` en docx_salida.rs (privada allí):
/// una racha de portadores con el mismo `detras` es un solo párrafo
/// de 1 pt en el escritor.
fn detras_portador_panel(b: &Bloque) -> Option<bool> {
    match b {
        Bloque::Forma {
            anclado: true,
            detras,
            ..
        } => Some(*detras),
        Bloque::Dibujo { anclado: true, .. } => Some(false),
        Bloque::ImagenAnclada { detras, .. } => Some(*detras),
        _ => None,
    }
}

/// Altura de flujo de los bloques de un panel entre dos índices
/// (v0.49, W3): la del escritor, no la del PDF — una racha de
/// portadores anclados con el mismo `detras` es UN párrafo de 1 pt
/// (el escritor los fusiona; contarlos uno a uno dejaba el
/// espaciador 4 pt corto en la portada: 5 anclajes antes de la
/// COLECCIÓN frontal), un Espaciador es su alto, un párrafo es su
/// línea + después + antes, y una imagen en línea aporta antes +
/// LINEA_IMAGEN_PANEL_PT + después (su altura no cuenta: desborda
/// la caja de línea). Los márgenes son los del panel (2 pt).
fn altura_flujo_panel(
    bloques: &[(Bloque, f32)],
    desde: usize,
    hasta: usize,
    pagina: &PaginaExtraida,
    paso_cuerpo: f32,
    despues_cuerpo_pt: f32,
) -> f32 {
    let margenes = (
        MARGEN_PANEL_PT,
        MARGEN_PANEL_PT,
        MARGEN_PANEL_PT,
        MARGEN_PANEL_PT,
    );
    let mut altura = 0.0;
    let mut i = desde;
    while i < hasta.min(bloques.len()) {
        match &bloques[i].0 {
            b if detras_portador_panel(b).is_some() => {
                let detras = detras_portador_panel(b);
                altura += 1.0;
                i += 1;
                while i < hasta.min(bloques.len())
                    && detras_portador_panel(&bloques[i].0).is_some()
                    && detras_portador_panel(&bloques[i].0) == detras
                {
                    i += 1;
                }
            }
            Bloque::CuadroTexto { .. } => {
                altura += 1.0;
                i += 1;
            }
            Bloque::Espaciador { alto_pt } => {
                altura += *alto_pt;
                i += 1;
            }
            Bloque::Parrafo {
                fin,
                paso_linea_pt,
                espacio_despues_pt,
                espacio_antes_pt,
                ..
            } => {
                let paso = if *paso_linea_pt > 0.0 {
                    *paso_linea_pt
                } else {
                    fin.1.max(6.0) * paso_cuerpo.max(1.0)
                };
                let despues = if *espacio_despues_pt >= 0.0 {
                    *espacio_despues_pt
                } else if despues_cuerpo_pt >= 0.0 {
                    // (v0.55, R2b) El escritor pone 0 al párrafo sin
                    // medir cuando existe mediana.
                    0.0
                } else {
                    6.0
                };
                let antes = if *espacio_antes_pt > 0.0 {
                    *espacio_antes_pt
                } else {
                    0.0
                };
                let n = renglones_en_word(pagina, bloques[i].1, fin.0, margenes)
                    .unwrap_or_else(|| {
                        ((fin.0 - bloques[i].1) / paso.max(1.0)).round() as usize + 1
                    })
                    .max(1);
                altura += n as f32 * paso + despues + antes;
                i += 1;
            }
            Bloque::Imagen {
                espacio_antes_pt, ..
            } => {
                // La imagen en línea aporta su antes + la altura de
                // flujo de su línea (7,5 pt, no su alto) + el después
                // del cuerpo que el escritor pone a su párrafo.
                // (v0.55, R2b) El escritor pone 0 al párrafo de la
                // imagen (el hueco lo lleva el antes siguiente).
                let despues = 0.0;
                altura += *espacio_antes_pt + LINEA_IMAGEN_PANEL_PT + despues;
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    altura
}

fn ajustar_pagina_panel(
    bloques: &mut Vec<(Bloque, f32)>,
    pagina: &PaginaExtraida,
    paso_cuerpo: f32,
    despues_cuerpo_pt: f32,
) -> usize {
    if !pagina.es_panel_impuesto {
        return 0;
    }
    // Márgenes de la sección del panel (v0.33): 2 pt, no los del
    // documento (53 pt a la izquierda en el Cosmos: medir contra
    // ellos dejaría la sangría 51 pt corta y el título a x≈102).
    let margen_izq = 2.0;
    let renglones = renglones_pagina(pagina);
    // (v0.49, W3) Partir un párrafo de panel cuyas líneas visuales
    // mezclan tamaños: cada línea visual pasa a ser un párrafo
    // propio, porque la recurrencia fija una línea por párrafo y con
    // las líneas fusionadas el hueco no cuadra (los autores de la
    // portada —ANTXÓN + SILBIA en un solo párrafo— exigían L_en52 =
    // 60,2 pt para un hueco y 5,07 pt para el anterior). Solo si cada
    // corrida es una línea (1:1); si no, no se parte y queda como
    // residual. El espacio que parrafo_de_lineas añade al unir las
    // líneas se recorta de cada corrida.
    let mut i = 0;
    while i < bloques.len() {
        let (renglones_parrafo, corridas) = match &bloques[i].0 {
            Bloque::Parrafo { corridas, fin, .. } => {
                let y = bloques[i].1;
                let renglones_parrafo: Vec<f32> = renglones
                    .iter()
                    .filter(|(yb, _, _)| *yb >= y - 1.0 && *yb <= fin.0 + 1.0)
                    .map(|(yb, _, _)| *yb)
                    .collect();
                (renglones_parrafo, corridas.clone())
            }
            _ => {
                i += 1;
                continue;
            }
        };
        let (min_t, max_t) = corridas.iter().fold(
            (f32::INFINITY, 0.0f32),
            |(a, b), c| (a.min(c.tamano), b.max(c.tamano)),
        );
        if renglones_parrafo.len() >= 2
            && renglones_parrafo.len() == corridas.len()
            && max_t - min_t > 0.5
        {
            let original = bloques[i].0.clone();
            let nuevos: Vec<(Bloque, f32)> = corridas
                .iter()
                .zip(renglones_parrafo.iter())
                .map(|(corrida, yb)| {
                    let mut c = corrida.clone();
                    c.texto = c.texto.trim_end().to_string();
                    let mut p = original.clone();
                    if let Bloque::Parrafo {
                        corridas: cs,
                        fin,
                        paso_linea_pt,
                        ..
                    } = &mut p
                    {
                        *cs = vec![c];
                        *fin = (*yb, corrida.tamano);
                        *paso_linea_pt = 0.0;
                    }
                    (p, *yb)
                })
                .collect();
            let n = nuevos.len();
            bloques.splice(i..i + 1, nuevos);
            i += n;
        } else {
            i += 1;
        }
    }
    let mut con_sangria = 0usize;
    for (b, y) in bloques.iter_mut() {
        let (fin_y, centrado, lista, alineacion_derecha, tiene_sangria) =
            match b {
                Bloque::Parrafo {
                    fin,
                    sangria_izquierda_pt,
                    centrado,
                    lista,
                    alineacion_derecha,
                    ..
                } => (
                    fin.0,
                    *centrado,
                    lista.is_some(),
                    *alineacion_derecha,
                    sangria_izquierda_pt.is_some(),
                ),
                _ => continue,
            };
        if tiene_sangria || centrado || lista || alineacion_derecha {
            continue;
        }
        // Renglones del párrafo: baselines en [y, fin].
        let mut x0_min = f32::INFINITY;
        let mut x0_max = f32::NEG_INFINITY;
        let mut n = 0usize;
        for (yb, x0, _x1) in &renglones {
            if *yb < *y - 1.0 || *yb > fin_y + 1.0 {
                continue;
            }
            x0_min = x0_min.min(*x0);
            x0_max = x0_max.max(*x0);
            n += 1;
        }
        if n == 0 || !x0_min.is_finite() {
            continue;
        }
        // Borde izquierdo común (tolerancia 3 pt, como el centrado)
        // y lejos del margen (≥40 pt, como la sangría de capítulo).
        if x0_max - x0_min > 3.0 {
            continue;
        }
        let sangria_pt = x0_min - margen_izq;
        if sangria_pt < 40.0 {
            continue;
        }
        if let Bloque::Parrafo {
            sangria_izquierda_pt,
            ..
        } = b
        {
            *sangria_izquierda_pt = Some(sangria_pt);
            con_sangria += 1;
        }
    }
    // (v0.49, W3) Líneas exactas por recurrencia + espaciador
    // calibrado. Regla: entre dos párrafos de panel con línea exacta,
    // el hueco entre baselines es 0,2·Lᵢ + 0,8·Lᵢ₊₁ (+ después del
    // anterior + altura de los bloques intermedios), medido en LO a
    // 0,01 pt (v0.48). La L de un párrafo multilínea la fija su propio
    // vano; la de uno de una línea se resuelve del hueco anterior; el
    // residuo de un hueco hacia un párrafo multilínea (L ya fijada)
    // va al después del anterior; el hueco con una imagen en línea
    // se absorbe igual, con su altura de flujo 7,5 pt. La primera
    // baseline se calibra con un Espaciador antes del primer párrafo
    // de texto (margen 2 + empuje de cabecera 20,65 + altura previa
    // + 0,8·L₁).
    let mut textos: Vec<usize> = Vec::new();
    for (idx, (b, _)) in bloques.iter().enumerate() {
        if let Bloque::Parrafo { corridas, .. } = b {
            if corridas.iter().any(|c| !c.texto.trim().is_empty()) {
                textos.push(idx);
            }
        }
    }
    if textos.is_empty() {
        return con_sangria;
    }
    let mut datos: Vec<(f32, f32, usize, f32)> = Vec::new();
    for &idx in &textos {
        let (y, fin_y, tam_max) = match &bloques[idx].0 {
            Bloque::Parrafo { corridas, fin, .. } => (
                bloques[idx].1,
                fin.0,
                corridas.iter().map(|c| c.tamano).fold(0.0f32, f32::max),
            ),
            _ => (0.0, 0.0, 0.0),
        };
        let k = renglones
            .iter()
            .filter(|(yb, _, _)| *yb >= y - 1.0 && *yb <= fin_y + 1.0)
            .count();
        datos.push((y, fin_y, k, tam_max));
    }
    let mut lineas_exactas: Vec<f32> = vec![0.0; textos.len()];
    let mut despues: Vec<f32> = vec![0.0; textos.len()];
    for n in 0..textos.len() {
        let (y1, y2, k, tam_max) = datos[n];
        if k >= 2 && y2 > y1 {
            lineas_exactas[n] = (y2 - y1) / (k as f32 - 1.0);
        } else if n == 0 || k >= 2 {
            lineas_exactas[n] = 1.2 * tam_max.max(6.0);
        }
    }
    for n in 0..textos.len().saturating_sub(1) {
        let (_, y2_n, _, _) = datos[n];
        let (y1_s, _, k_s, _) = datos[n + 1];
        let hueco = y1_s - y2_n;
        let medio = altura_flujo_panel(
            bloques,
            textos[n] + 1,
            textos[n + 1],
            pagina,
            paso_cuerpo,
            despues_cuerpo_pt,
        );
        let l_n = lineas_exactas[n];
        if k_s >= 2 {
            let resto = hueco - 0.2 * l_n - medio - 0.8 * lineas_exactas[n + 1];
            despues[n] = resto.max(0.0);
        } else {
            let l_s = (hueco - 0.2 * l_n - medio) / 0.8;
            if l_s >= 1.0 {
                lineas_exactas[n + 1] = l_s;
            } else {
                lineas_exactas[n + 1] = 1.0;
                despues[n] = (hueco - 0.2 * l_n - medio - 0.8).max(0.0);
            }
        }
    }
    for (n, &idx) in textos.iter().enumerate() {
        if let Bloque::Parrafo {
            paso_linea_pt,
            linea_exacta_panel,
            espacio_antes_pt,
            espacio_despues_pt,
            ..
        } = &mut bloques[idx].0
        {
            *paso_linea_pt = lineas_exactas[n];
            *linea_exacta_panel = true;
            *espacio_antes_pt = 0.0;
            *espacio_despues_pt = despues[n];
        }
    }
    let idx_primero = textos[0];
    let (y1, _, _, _) = datos[0];
    let l1 = lineas_exactas[0];
    let ya_espaciador =
        idx_primero > 0 && matches!(bloques[idx_primero - 1].0, Bloque::Espaciador { .. });
    let hasta_previa = if ya_espaciador {
        idx_primero - 1
    } else {
        idx_primero
    };
    let altura_previa = altura_flujo_panel(
        bloques,
        0,
        hasta_previa,
        pagina,
        paso_cuerpo,
        despues_cuerpo_pt,
    );
    let alto = (y1 - MARGEN_PANEL_PT - EMPUJE_CABECERA_PT - altura_previa - 0.8 * l1)
        .clamp(0.0, 400.0);
    if ya_espaciador {
        if let Bloque::Espaciador { alto_pt } = &mut bloques[idx_primero - 1].0 {
            *alto_pt = alto;
        }
    } else {
        bloques.insert(
            idx_primero,
            (
                Bloque::Espaciador { alto_pt: alto },
                (y1 - alto).max(0.0),
            ),
        );
    }
    con_sangria
}

/// Renglones visuales de una página (v0.40): agrupa los fragmentos
/// por baseline (tolerancia 1.5 pt, como `renglones_en_word`) y
/// devuelve (baseline, x0, x1) por renglón. Un renglón puede mezclar
/// dos columnas si comparten baseline (la línea multisegmento): su
/// x0-x1 las abarca a las dos y se clasifica como solape.
fn renglones_pagina(pagina: &PaginaExtraida) -> Vec<(f32, f32, f32)> {
    let mut lineas: Vec<(f32, f32, f32)> = Vec::new();
    for f in &pagina.fragmentos {
        if f.texto.trim().is_empty() {
            continue;
        }
        let x1 = f.x + f.ancho;
        if let Some(l) = lineas.iter_mut().find(|(y, _, _)| (f.y - *y).abs() <= 1.5) {
            l.1 = l.1.min(f.x);
            l.2 = l.2.max(x1);
        } else {
            lineas.push((f.y, f.x, x1));
        }
    }
    lineas.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    lineas
}

/// ¿Ocupa este bloque altura en el flujo? (v0.40) Los portadores de
/// anclajes (banda, dibujo, forma, foto anclada, cuadro de texto),
/// los espaciadores, los marcadores y los cambios de sección no son
/// contenido fluido: un párrafo tras ellos sigue siendo "el primero
/// de la página" y su espacio-antes se ignora tras el salto.
fn es_bloque_real(b: &Bloque) -> bool {
    matches!(
        b,
        Bloque::Parrafo { .. }
            | Bloque::Tabla { .. }
            | Bloque::Imagen { .. }
            | Bloque::FilaImagenes { .. }
            | Bloque::Dibujo {
                anclado: false,
                ..
            }
            | Bloque::Forma {
                anclado: false,
                ..
            }
    )
}

/// Altura en el flujo de los bloques antes de `idx` (v0.40): la de
/// `altura_bloques_anteriores`, corregida por las sangrías laterales
/// derechas — un párrafo estrechado a su columna medida ocupa en
/// Word sus renglones del PDF, no los que `renglones_en_word`
/// estima a todo lo ancho. Solo se corrige con sangría derecha: una
/// sangría solo izquierda ya la recoge `renglones_en_word` por la x
/// inicial del párrafo en el PDF.
fn altura_flujo_hasta(
    bloques: &[(Bloque, f32)],
    idx: usize,
    pagina: &PaginaExtraida,
    margenes: (f32, f32, f32, f32),
    paso_cuerpo: f32,
    despues_cuerpo_pt: f32,
) -> f32 {
    let mut alto = altura_bloques_anteriores(
        bloques,
        idx,
        pagina,
        margenes,
        paso_cuerpo,
        despues_cuerpo_pt,
    );
    for (b, y) in &bloques[..idx.min(bloques.len())] {
        if let Bloque::Parrafo {
            sangria_derecha_pt,
            fin,
            paso_linea_pt,
            ..
        } = b
        {
            if sangria_derecha_pt.is_none() {
                continue;
            }
            let paso = if *paso_linea_pt > 0.0 {
                *paso_linea_pt
            } else {
                fin.1.max(6.0) * paso_cuerpo.max(1.0)
            };
            let pdf = ((fin.0 - *y) / paso.max(1.0)).round() as usize + 1;
            if let Some(word) = renglones_en_word(pagina, *y, fin.0, margenes) {
                alto += (pdf as f32 - word.max(1) as f32) * paso;
            }
        }
    }
    alto
}

/// Columna (x0, x1, nº de fragmentos) de un párrafo según sus
/// fragmentos del PDF (v0.40, para los pies de figuras ancladas).
/// La tolerancia es 0.6 pt: dos líneas de columnas distintas
/// pueden tener baselines a 1 pt (pie 15.3 del Cosmos: cuerpo
/// 537.9 y pie 538.9) y con la tolerancia de 1.5 de
/// renglones_pagina se fusionarían en un renglón que cubre ambas
/// columnas y no se podría distinguir el texto lateral del pie.
fn columna_parrafo(
    pagina: &PaginaExtraida,
    y: f32,
    fin_y: f32,
) -> (f32, f32, usize) {
    let mut x0 = f32::INFINITY;
    let mut x1 = f32::NEG_INFINITY;
    let mut n = 0usize;
    for f in &pagina.fragmentos {
        if f.texto.trim().is_empty() {
            continue;
        }
        if f.y < y - 0.6 || f.y > fin_y + 0.6 {
            continue;
        }
        x0 = x0.min(f.x);
        x1 = x1.max(f.x + f.ancho);
        n += 1;
    }
    (x0, x1, n)
}

/// ¿Es este párrafo la continuación de un pie ("debido a la
/// ruptura...", misma regla que unir_pie_partido: empieza en
/// minúscula, mismo estilo y tamaño ±2 pt, sin número de figura)?
fn es_continuacion_pie(b: &Bloque, estilo0: Estilo, tam0: f32) -> bool {
    match b {
        Bloque::Parrafo {
            corridas,
            lista,
            estilo,
            ..
        } => {
            if lista.is_some() || *estilo != estilo0 || es_pie_figura(b) {
                return false;
            }
            let texto: String =
                corridas.iter().map(|c| c.texto.as_str()).collect();
            let t = texto.trim_start();
            if t.is_empty() {
                return false;
            }
            let tam = corridas
                .iter()
                .map(|c| c.tamano)
                .fold(0.0f32, f32::max);
            if (tam - tam0).abs() > 2.0 {
                return false;
            }
            t.chars().next().map(|c| c.is_lowercase()).unwrap_or(false)
        }
        _ => false,
    }
}

/// Lado a lado con imágenes ancladas (v0.40). Regla general: cuando
/// una foto y un bloque de texto se solapan en y sin solaparse en x,
/// la foto se ancla con su posición medida del PDF (wp:anchor, mismo
/// patrón que bandas y cuadros) y el texto conserva su columna
/// medida con sangrías (nada de columnas iguales forzadas). Cada
/// foto conserva su tamaño y posición reales. Además, una fila de
/// fotos que no cabe en el ancho útil ya sale como figuras
/// independientes ancladas (ver bloques_para_banda); aquí se les
/// unen sus pies y se colocan.
/// - La detección es geométrica sobre los renglones del PDF: los
///   renglones que solapan la foto en y y caen a un solo lado de
///   ella (sin solaparla en x) son el texto lateral. Si hay texto a
///   ambos lados o solapándola, no es lado a lado y no se toca.
/// - El texto lateral se estrecha a su columna medida (sangrías
///   izquierda/derecha); las que ya trae (columna lateral, capítulo)
///   no se sobrescriben.
/// - Cada pie de una figura anclada se estrecha a su columna
///   medida (bajo su foto); y si su y se solapa con el texto
///   lateral (el cuerpo sigue por debajo de él), se ancla como
///   cuadro de texto en su posición medida, con sus continuaciones
///   reunidas (ver paso 3.5).
/// - El primer párrafo lateral y cada pie se colocan en su y medida:
///   Espaciador (fórmula del título de capítulo, con
///   `Config::desplazamiento_lo_pt_lado_a_lado`) si es el primer bloque real de la
///   página — el espacio-antes se ignora tras el salto — y
///   espacio-antes medido (fórmula del post-pase de huecos) si va
///   tras contenido fluido.
/// - No actúa en páginas con secciones a 2+ columnas: las sangrías
///   se miden sobre el ancho útil y dentro de una columna estrecha
///   estrecharían el párrafo hasta desaparecer.
/// Devuelve (figuras ancladas, pies anclados como cuadro de texto).
fn anclar_lado_a_lado(
    bloques: &mut Vec<(Bloque, f32)>,
    pagina: &PaginaExtraida,
    margenes: (f32, f32, f32, f32),
    paso_cuerpo: f32,
    despues_cuerpo_pt: f32,
    config: &Config,
) -> (usize, usize) {
    if bloques
        .iter()
        .any(|(b, _)| matches!(b, Bloque::CambioColumnas { num, .. } if *num >= 2))
    {
        return (0, 0);
    }
    let ancho_util = (pagina.ancho_efectivo() - margenes.1 - margenes.3).max(100.0);
    let x0_util = margenes.3;
    let x1_util = margenes.3 + ancho_util;
    let renglones = renglones_pagina(pagina);
    // Rectángulo de cada foto de la página: la anclada lo trae; la
    // en línea se empareja con su imagen extraída por (y, ancho,
    // alto) — tiene que ser única o no se toca. Las ya recogidas en
    // columna lateral (sombreado) las deja su mecanismo.
    struct Foto {
        idx: usize,
        x: f32,
        y: f32,
        ancho: f32,
        alto: f32,
    }
    let mut fotos: Vec<Foto> = Vec::new();
    for (i, (b, y)) in bloques.iter().enumerate() {
        match b {
            Bloque::ImagenAnclada {
                x_pt, y_pt, ancho_pt, alto_pt, ..
            } => fotos.push(Foto {
                idx: i,
                x: *x_pt,
                y: *y_pt,
                ancho: *ancho_pt,
                alto: *alto_pt,
            }),
            Bloque::Imagen {
                ancho_pt, alto_pt, sombreado, ..
            } if sombreado.is_none() => {
                let mut candidatos = pagina.imagenes.iter().filter(|img| {
                    (img.y - *y).abs() <= 1.0
                        && (img.ancho_pt - *ancho_pt).abs() <= 1.0
                        && (img.alto_pt - *alto_pt).abs() <= 1.0
                });
                if let Some(img) = candidatos.next() {
                    if candidatos.next().is_none() {
                        fotos.push(Foto {
                            idx: i,
                            x: img.x,
                            y: img.y,
                            ancho: img.ancho_pt,
                            alto: img.alto_pt,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    if fotos.is_empty() {
        return (0, 0);
    }
    // Lado del texto de cada foto (Izquierda/Derecha) y su columna
    // medida, o None si no es lado a lado.
    let mut lado: Vec<Option<(bool, f32, f32)>> = vec![None; fotos.len()];
    for (k, foto) in fotos.iter().enumerate() {
        let mut izq: Vec<(f32, f32)> = Vec::new();
        let mut der: Vec<(f32, f32)> = Vec::new();
        let mut solapa = false;
        for (yb, x0, x1) in &renglones {
            if *yb < foto.y - 2.0 || *yb > foto.y + foto.alto + 2.0 {
                continue;
            }
            if *x1 <= foto.x + 2.0 {
                izq.push((*x0, *x1));
            } else if *x0 >= foto.x + foto.ancho - 2.0 {
                der.push((*x0, *x1));
            } else {
                solapa = true;
            }
        }
        if solapa || (izq.is_empty() == der.is_empty()) {
            continue;
        }
        let col = if !izq.is_empty() {
            let x0 = izq.iter().map(|(a, _)| *a).fold(f32::INFINITY, f32::min);
            let x1 = izq.iter().map(|(_, b)| *b).fold(0.0f32, f32::max);
            (true, x0, x1)
        } else {
            let x0 = der.iter().map(|(a, _)| *a).fold(f32::INFINITY, f32::min);
            let x1 = der.iter().map(|(_, b)| *b).fold(0.0f32, f32::max);
            (false, x0, x1)
        };
        lado[k] = Some(col);
    }
    // Sin texto lateral no hay nada que anclar en línea, pero las
    // figuras que ya vienen ancladas (fila que no cabía) sí tienen
    // pies que unir y colocar: solo se vuelve si tampoco hay
    // ancladas.
    if lado.iter().all(|l| l.is_none())
        && !fotos
            .iter()
            .any(|f| matches!(bloques[f.idx].0, Bloque::ImagenAnclada { .. }))
    {
        return (0, 0);
    }
    // 1. Las fotos en línea con texto al lado se anclan (en su
    // sitio; se conserva descripción y keepNext).
    let mut ancladas = fotos
        .iter()
        .filter(|f| matches!(bloques[f.idx].0, Bloque::ImagenAnclada { .. }))
        .count();
    for (k, foto) in fotos.iter().enumerate() {
        if lado[k].is_none() {
            continue;
        }
        if let Bloque::Imagen {
            medio,
            ancho_pt,
            alto_pt,
            descripcion,
            keep_next,
            ..
        } = bloques[foto.idx].0.clone()
        {
            bloques[foto.idx].0 = Bloque::ImagenAnclada {
                medio,
                x_pt: foto.x,
                y_pt: foto.y,
                ancho_pt,
                alto_pt,
                descripcion,
                detras: false,
                // (v0.43, Trabajador B) Lado a lado: la foto se ancla
                // a su párrafo portador, no a la página (ver
                // ancla_parrafo en documento_logico.rs).
                ancla_parrafo: true,
                keep_next,
            };
            ancladas += 1;
        }
    }
    // 2. Sangrías medidas en los párrafos laterales: solo los que
    // solapan la foto en y, con todos sus renglones del lado del
    // texto (ninguno al otro lado ni solapándola).
    for (k, foto) in fotos.iter().enumerate() {
        let Some((a_la_izquierda, _, _)) = lado[k] else {
            continue;
        };
        for (b, y) in bloques.iter_mut() {
            let (fin_y, _tam) = match b {
                Bloque::Parrafo { fin, .. } => *fin,
                _ => continue,
            };
            if *y > foto.y + foto.alto + 2.0 || fin_y < foto.y - 2.0 {
                continue;
            }
            let mut col_x0 = f32::INFINITY;
            let mut col_x1 = f32::NEG_INFINITY;
            let mut n_lado = 0usize;
            let mut n_otro = 0usize;
            let mut n_solapa = 0usize;
            for (yb, x0, x1) in &renglones {
                if *yb < *y - 1.0 || *yb > fin_y + 1.0 {
                    continue;
                }
                if *x1 <= foto.x + 2.0 {
                    if a_la_izquierda {
                        n_lado += 1;
                        col_x0 = col_x0.min(*x0);
                        col_x1 = col_x1.max(*x1);
                    } else {
                        n_otro += 1;
                    }
                } else if *x0 >= foto.x + foto.ancho - 2.0 {
                    if a_la_izquierda {
                        n_otro += 1;
                    } else {
                        n_lado += 1;
                        col_x0 = col_x0.min(*x0);
                        col_x1 = col_x1.max(*x1);
                    }
                } else {
                    n_solapa += 1;
                }
            }
            if n_lado == 0 || n_otro > 0 || n_solapa > 0 {
                continue;
            }
            // (v0.45, WC) Un párrafo centrado no se estrecha al lado
            // de la foto: estrechar su caja desplaza su centro
            // renderizado.
            if let Bloque::Parrafo {
                sangria_izquierda_pt,
                sangria_derecha_pt,
                centrado,
                ..
            } = b
            {
                let izq = (col_x0 - x0_util).max(0.0);
                let der = (x1_util - col_x1).max(0.0);
                if !*centrado && sangria_izquierda_pt.is_none() && izq > 0.5 {
                    *sangria_izquierda_pt = Some(izq);
                }
                if !*centrado && sangria_derecha_pt.is_none() && der > 0.5 {
                    *sangria_derecha_pt = Some(der);
                }
            }
        }
    }
    // 3. Los pies se unen a su figura (keepNext) antes de colocarlos.
    unir_figura_con_pie(bloques);
    // 3.5. Pies de las figuras ancladas: alineación con su figura y
    // anclaje cuando el flujo no los alcanza (v0.40). Todo pie de
    // una figura anclada se estrecha a su columna medida (sus
    // propios renglones), aunque no solape la foto en y: en el PDF
    // va bajo su foto, alineado con ella, no a todo lo ancho. Y si
    // el pie se solapa en y con texto lateral de otra columna (el
    // cuerpo sigue por debajo de su y, como el pie 15.3 del Cosmos,
    // cuyas dos líneas se intercalan con las dos últimas del
    // cuerpo), ningún espacio-antes lo puede subir a su y medida:
    // se ancla como cuadro de texto en su posición medida,
    // reuniendo sus continuaciones (los fragmentos de cuerpo entre
    // medias se quedan en flujo: son texto lateral, no parte del
    // pie). Se procesa en orden descendente de figura: quitar las
    // continuaciones solo desplaza índices ya procesados.
    let mut pies_anclados = 0usize;
    {
        let mut reclamados: std::collections::HashSet<usize> =
            std::collections::HashSet::new();
        for foto in fotos.iter().rev() {
            let Some(j) = buscar_pie_anclada(bloques, foto.idx, &reclamados) else {
                continue;
            };
            reclamados.insert(j);
            let (y_pie, fin_pie, estilo_pie, tam_pie, paso_pie, centrado_pie) =
                match &bloques[j].0 {
                    Bloque::Parrafo {
                        fin,
                        estilo,
                        corridas,
                        paso_linea_pt,
                        centrado,
                        ..
                    } => (
                        bloques[j].1,
                        fin.0,
                        *estilo,
                        corridas
                            .iter()
                            .map(|c| c.tamano)
                            .fold(0.0f32, f32::max)
                            .max(6.0),
                        *paso_linea_pt,
                        *centrado,
                    ),
                    _ => continue,
                };
            let (col_x0, col_x1, n_col) =
                columna_parrafo(pagina, y_pie, fin_pie);
            if n_col == 0 || !col_x0.is_finite() || !col_x1.is_finite() {
                continue;
            }
            // Continuaciones del pie: párrafos que empiezan en
            // minúscula con su mismo estilo y tamaño, en su misma
            // columna (bajo la foto). Entre medias solo se saltan
            // fragmentos de cuerpo de otra columna (no se solapan
            // con la del pie) y cambios de columna; un párrafo a
            // todo lo ancho o un pie nuevo corta la búsqueda. Las
            // líneas intercaladas cuerpo/pie también pueden venir
            // como tabla de 2 columnas: la continuación del pie es
            // una celda de la columna del pie (sus líneas llevan su
            // propia x y baseline en lineas_x/lineas_y).
            let mut continuaciones: Vec<usize> = Vec::new();
            // (bloque tabla, fila, columna, primera baseline,
            // última baseline) de cada celda-continuación.
            let mut cont_tabla: Vec<(usize, usize, usize, f32, f32)> = Vec::new();
            let mut k = j + 1;
            while k < bloques.len() {
                match &bloques[k].0 {
                    Bloque::Tabla { filas, .. } => {
                        let mut halladas = false;
                        for (ri, fila) in filas.iter().enumerate() {
                            for (ci, celda) in fila.iter().enumerate() {
                                let mut en_columna = false;
                                let mut tam_celda = 0.0f32;
                                let mut texto_celda = String::new();
                                let mut y_min = f32::INFINITY;
                                let mut y_max = f32::NEG_INFINITY;
                                for (li, linea) in celda.lineas.iter().enumerate() {
                                    let (lx0, lx1) = celda
                                        .lineas_x
                                        .get(li)
                                        .copied()
                                        .unwrap_or((0.0, 0.0));
                                    if lx0 <= col_x1 + 2.0 && lx1 >= col_x0 - 2.0 {
                                        en_columna = true;
                                    }
                                    if let Some(yb) = celda.lineas_y.get(li) {
                                        y_min = y_min.min(*yb);
                                        y_max = y_max.max(*yb);
                                    }
                                    for c in linea {
                                        tam_celda = tam_celda.max(c.tamano);
                                        texto_celda.push_str(&c.texto);
                                    }
                                }
                                if !en_columna || texto_celda.trim().is_empty() {
                                    continue;
                                }
                                let t = texto_celda.trim_start();
                                if !t
                                    .chars()
                                    .next()
                                    .map(|c| c.is_lowercase())
                                    .unwrap_or(false)
                                {
                                    continue;
                                }
                                if (tam_celda - tam_pie).abs() > 2.0 {
                                    continue;
                                }
                                cont_tabla.push((k, ri, ci, y_min, y_max));
                                halladas = true;
                            }
                        }
                        if halladas {
                            k += 1;
                        } else {
                            break;
                        }
                    }
                    Bloque::Parrafo { fin, .. } => {
                        let (cx0, cx1, n) =
                            columna_parrafo(pagina, bloques[k].1, fin.0);
                        if n == 0 {
                            break;
                        }
                        let solapa_col = cx0 <= col_x1 + 2.0 && cx1 >= col_x0 - 2.0;
                        if solapa_col
                            && es_continuacion_pie(&bloques[k].0, estilo_pie, tam_pie)
                        {
                            continuaciones.push(k);
                            k += 1;
                        } else if !solapa_col {
                            k += 1;
                        } else {
                            break;
                        }
                    }
                    Bloque::CambioColumnas { .. } => {
                        k += 1;
                    }
                    _ => break,
                }
            }
            // Fin del pie entero (con sus continuaciones): el bloque
            // del pie solo trae su primera línea.
            let mut fin_ult = fin_pie;
            for &ck in &continuaciones {
                if let Bloque::Parrafo { fin, .. } = &bloques[ck].0 {
                    fin_ult = fin_ult.max(fin.0);
                }
            }
            for &(_, _, _, _, y_max) in &cont_tabla {
                if y_max.is_finite() {
                    fin_ult = fin_ult.max(y_max);
                }
            }
            // ¿El pie se solapa en y con texto lateral? (Sus líneas
            // se intercalan con las del cuerpo: el cuerpo sigue por
            // debajo de su y, así que el flujo no lo puede subir a
            // su sitio. El cuerpo ya viene partido en bloques — su
            // fin puede quedar por encima del pie — así que se
            // buscan los fragmentos laterales que se intercalan con
            // él, en otra columna. Se usan los fragmentos crudos,
            // no los renglones agrupados (ver columna_parrafo).
            let mut solapa = false;
            for f in &pagina.fragmentos {
                if f.texto.trim().is_empty() {
                    continue;
                }
                if f.y < y_pie - 1.0 || f.y > fin_ult + 1.0 {
                    continue;
                }
                if f.x + f.ancho < col_x0 - 2.0 || f.x > col_x1 + 2.0 {
                    solapa = true;
                    break;
                }
            }
            // Sangrías que conservan el ancho medido del pie: la
            // izquierda es su x0 menos el margen; la derecha, lo
            // que falta para que el ancho sea el medido (si el pie
            // empieza a la izquierda del margen, la izquierda es 0
            // y la derecha absorbe la diferencia).
            let sangria_pie = |cx0: f32, cx1: f32| -> (f32, f32) {
                let izq = (cx0 - x0_util).max(0.0);
                let der = (ancho_util - (cx1 - cx0) - izq).max(0.0);
                (izq, der)
            };
            // (v0.69, R52) Pie con reserva grande: si colocarlo en
            // flujo exige un espacio-antes mayor de 48 pt, esa
            // reserva es casi toda la altura de su figura anclada
            // (el portador cuenta 1 pt en el flujo) y se acumula
            // página tras página en el documento continuo: cada
            // versión que ancla más elementos añadía ~1 página de
            // reflujo. Cuando debajo del pie no sigue flujo en su
            // columna (lo siguiente es otra figura anclada, su pie
            // o el fin de la página), el pie se ancla como cuadro
            // en su posición medida — igual que el caso solapa — y
            // la reserva desaparece sin solapar nada: figura y pie
            // se mueven con sus portadores conservando su distancia.
            // Si sigue cuerpo en su columna, la reserva es la que
            // impide que el cuerpo se meta bajo la figura: se queda.
            let antes_reserva = y_pie
                - (margenes.0
                    + altura_flujo_hasta(
                        bloques,
                        j,
                        pagina,
                        margenes,
                        paso_cuerpo,
                        despues_cuerpo_pt,
                    ))
                - 0.905 * tam_pie;
            let flujo_debajo = bloques.iter().enumerate().any(|(k, (b, y))| {
                if k <= j || continuaciones.contains(&k) || *y <= fin_ult + 1.0 {
                    return false;
                }
                match b {
                    Bloque::Parrafo { fin, .. } => {
                        let (cx0, cx1, n) = columna_parrafo(pagina, *y, fin.0);
                        n > 0 && cx0 <= col_x1 + 2.0 && cx1 >= col_x0 - 2.0
                    }
                    Bloque::Tabla { .. } => true,
                    _ => false,
                }
            });
            if solapa || (antes_reserva > 48.0 && !flujo_debajo) {
                // Anclar el pie con sus continuaciones reunidas
                // (párrafos y celdas de tabla, en orden de y).
                let mut corridas = match &bloques[j].0 {
                    Bloque::Parrafo { corridas, .. } => corridas.clone(),
                    _ => Vec::new(),
                };
                let mut x0 = col_x0;
                let mut x1 = col_x1;
                // (baseline, corridas) de cada continuación.
                let mut partes: Vec<(f32, Vec<Corrida>)> = Vec::new();
                for &ck in &continuaciones {
                    let (cy, cfin) = match &bloques[ck].0 {
                        Bloque::Parrafo { fin, .. } => (bloques[ck].1, fin.0),
                        _ => continue,
                    };
                    let (ccx0, ccx1, _) = columna_parrafo(pagina, cy, cfin);
                    if ccx0.is_finite() {
                        x0 = x0.min(ccx0);
                    }
                    if ccx1.is_finite() {
                        x1 = x1.max(ccx1);
                    }
                    let corridas2 = match &bloques[ck].0 {
                        Bloque::Parrafo { corridas, .. } => corridas.clone(),
                        _ => Vec::new(),
                    };
                    partes.push((cy, corridas2));
                }
                for &(tk, ri, ci, y_min, _) in &cont_tabla {
                    if let Bloque::Tabla { filas, .. } = &bloques[tk].0 {
                        if let Some(celda) = filas.get(ri).and_then(|f| f.get(ci)) {
                            for li in 0..celda.lineas.len() {
                                let (lx0, lx1) = celda
                                    .lineas_x
                                    .get(li)
                                    .copied()
                                    .unwrap_or((0.0, 0.0));
                                if lx0.is_finite() {
                                    x0 = x0.min(lx0);
                                }
                                if lx1.is_finite() {
                                    x1 = x1.max(lx1);
                                }
                            }
                            let corridas2: Vec<Corrida> = celda
                                .lineas
                                .iter()
                                .flat_map(|l| l.iter().cloned())
                                .collect();
                            partes.push((
                                if y_min.is_finite() {
                                    y_min
                                } else {
                                    y_pie + 1.0
                                },
                                corridas2,
                            ));
                        }
                    }
                }
                partes.sort_by(|a, b| {
                    a.0.partial_cmp(&b.0)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                for (_, corridas2) in partes {
                    if corridas2.iter().all(|c| c.texto.trim().is_empty()) {
                        continue;
                    }
                    if let Some(ult) =
                        corridas.iter_mut().rev().find(|c| !c.texto.is_empty())
                    {
                        if ult.texto.ends_with('-') {
                            ult.texto.pop();
                        } else if !ult.texto.ends_with(' ')
                            && !corridas2
                                .first()
                                .map(|c| c.texto.starts_with(' '))
                                .unwrap_or(false)
                        {
                            ult.texto.push(' ');
                        }
                    }
                    corridas.extend(corridas2);
                }
                // Vaciar las celdas-continuación (su texto ya está
                // en el cuadro; el resto de la tabla — el cuerpo —
                // se queda).
                for &(tk, ri, ci, _, _) in &cont_tabla {
                    if let Bloque::Tabla { filas, .. } = &mut bloques[tk].0 {
                        if let Some(celda) = filas
                            .get_mut(ri)
                            .and_then(|f| f.get_mut(ci))
                        {
                            celda.lineas = Vec::new();
                            celda.lineas_x = Vec::new();
                            celda.lineas_y = Vec::new();
                            celda.fin_x = 0.0;
                        }
                    }
                }
                let paso = if paso_pie > 0.0 {
                    paso_pie
                } else {
                    tam_pie * 1.2
                };
                bloques[j].0 = Bloque::CuadroTexto {
                    x_pt: x0,
                    y_pt: y_pie - 0.9 * tam_pie,
                    ancho_pt: (x1 - x0).max(20.0),
                    // Texto + un renglón de reserva: la fuente
                    // sustituta de LibreOffice es más ancha y puede
                    // envolver una línea más; el cuadro es
                    // transparente y su altura no mueve el flujo.
                    alto_pt: ((fin_ult - y_pie) + 2.0 * paso).max(paso),
                    parrafos: vec![ParrafoTexto {
                        corridas,
                        estilo: estilo_pie,
                        lista: None,
                        centrado: centrado_pie,
                    }],
                    borde: None,
                    relleno: None,
                    // Pie sobre la página blanca (no sobre foto): su
                    // texto claro sí se oscurece en el post-pase.
                    sobre_foto: false,
                    rotacion_grados: 0.0,
                    // (v0.53) Ancla absoluta por defecto; el pase de
                    // anclaje la pasa a párrafo fuera de diapositivas.
                    ancla_parrafo: false,
                    anclado: true,
                    espacio_antes_pt: 0.0,
                    radio_pt: 0.0,
                };
                for &ck in continuaciones.iter().rev() {
                    bloques.remove(ck);
                }
                pies_anclados += 1;
            } else {
                // En flujo, pero estrechado a su columna medida (el
                // pie y cada continuación, con su propia columna).
                let mut idxs = vec![j];
                idxs.extend(continuaciones.iter().copied());
                for idx in idxs {
                    let (cy, cfin) = match &bloques[idx].0 {
                        Bloque::Parrafo { fin, .. } => (bloques[idx].1, fin.0),
                        _ => continue,
                    };
                    let (ccx0, ccx1, n) = columna_parrafo(pagina, cy, cfin);
                    if n == 0 || !ccx0.is_finite() || !ccx1.is_finite() {
                        continue;
                    }
                    let (izq, der) = sangria_pie(ccx0, ccx1);
                    // (v0.45, WC) Un pie centrado no se estrecha a
                    // su columna medida: estrechar su caja desplaza
                    // su centro renderizado.
                    if let Bloque::Parrafo {
                        sangria_izquierda_pt,
                        sangria_derecha_pt,
                        centrado,
                        ..
                    } = &mut bloques[idx].0
                    {
                        if !*centrado && sangria_izquierda_pt.is_none() && izq > 0.5 {
                            *sangria_izquierda_pt = Some(izq);
                        }
                        if !*centrado && sangria_derecha_pt.is_none() && der > 0.5 {
                            *sangria_derecha_pt = Some(der);
                        }
                    }
                }
            }
        }
    }
    // 4. Colocación vertical medida: el primer párrafo lateral y
    // cada pie, en su y medida. Espaciador si es el primer bloque
    // real de la página; espacio-antes si va tras contenido fluido.
    // Se colocan en orden de bloque y se recalcula el índice del
    // pie tras cada inserción (las inserciones desplazan los
    // índices posteriores).
    let mut colocar: Vec<usize> = Vec::new();
    // Primer párrafo lateral (el primero con sangría de este pase):
    // se reconoce porque solapa alguna foto en y y trae sangría.
    for (i, (b, y)) in bloques.iter().enumerate() {
        if !matches!(b, Bloque::Parrafo { .. }) {
            continue;
        }
        let solapa_foto = fotos.iter().any(|foto| {
            let fin = match b {
                Bloque::Parrafo { fin, .. } => fin.0,
                _ => *y,
            };
            *y <= foto.y + foto.alto + 2.0 && fin >= foto.y - 2.0
        });
        if !solapa_foto {
            continue;
        }
        let con_sangria = matches!(
            b,
            Bloque::Parrafo {
                sangria_izquierda_pt: Some(_),
                ..
            } | Bloque::Parrafo {
                sangria_derecha_pt: Some(_),
                ..
            }
        );
        if con_sangria {
            colocar.push(i);
            break;
        }
    }
    // Pies de las figuras ancladas (primer fragmento de cada pie).
    {
        let mut reclamados: std::collections::HashSet<usize> = std::collections::HashSet::new();
        let idxs: Vec<usize> = fotos.iter().map(|f| f.idx).collect();
        for idx in idxs {
            if let Some(j) = buscar_pie_anclada(bloques, idx, &reclamados) {
                reclamados.insert(j);
                if !colocar.contains(&j) {
                    colocar.push(j);
                }
            }
        }
    }
    colocar.sort_unstable();
    let mut desp = 0usize;
    for idx_orig in colocar {
        // La inserción de un Espaciador ante una entrada desplaza
        // una posición todas las posteriores.
        let idx = idx_orig + desp;
        let (base_y, tam_max, estilo) = match &bloques[idx].0 {
            Bloque::Parrafo {
                corridas, estilo, ..
            } => (
                bloques[idx].1,
                corridas
                    .iter()
                    .map(|c| c.tamano)
                    .fold(0.0f32, f32::max)
                    .max(6.0),
                *estilo,
            ),
            _ => continue,
        };
        let es_primero_real = !bloques[..idx].iter().any(|(b, _)| es_bloque_real(b));
        if es_primero_real {
            let antes_estilo = match estilo {
                Estilo::Titulo1 => 12.0,
                Estilo::Titulo2 => 10.0,
                Estilo::Titulo3 => 8.0,
                _ => 0.0,
            };
            let altura_arriba = altura_flujo_hasta(
                bloques,
                idx,
                pagina,
                margenes,
                paso_cuerpo,
                despues_cuerpo_pt,
            );
            let alto = (base_y
                - 0.9 * tam_max
                - antes_estilo
                - margenes.0
                - altura_arriba
                - config.desplazamiento_lo_pt_lado_a_lado)
                .clamp(0.0, 400.0);
            if alto <= 5.0 {
                continue;
            }
            if let Bloque::Parrafo {
                espacio_antes_pt, ..
            } = &mut bloques[idx].0
            {
                *espacio_antes_pt = 0.0;
            }
            bloques.insert(
                idx,
                (
                    Bloque::Espaciador { alto_pt: alto },
                    (base_y - alto).max(0.0),
                ),
            );
            desp += 1;
        } else {
            let ya_tiene_antes = matches!(
                &bloques[idx].0,
                Bloque::Parrafo {
                    espacio_antes_pt,
                    ..
                } if *espacio_antes_pt > 0.0
            );
            // Si el pie sigue directamente a su figura, el antes que
            // trae lo puso el post-pase de huecos con la geometría
            // en línea (ahora anclada) y se recalcula; si no, solo
            // se pone si no trae ya uno medido.
            let sigue_a_su_figura = idx > 0
                && matches!(&bloques[idx - 1].0, Bloque::ImagenAnclada { .. });
            if ya_tiene_antes && !sigue_a_su_figura {
                continue;
            }
            let fondo_flujo = margenes.0
                + altura_flujo_hasta(
                    bloques,
                    idx,
                    pagina,
                    margenes,
                    paso_cuerpo,
                    despues_cuerpo_pt,
                );
            let antes =
                (base_y - fondo_flujo - 0.905 * tam_max).clamp(0.0, 400.0);
            if antes <= 5.0 {
                continue;
            }
            if let Bloque::Parrafo {
                espacio_antes_pt, ..
            } = &mut bloques[idx].0
            {
                *espacio_antes_pt = antes;
            }
        }
    }
    (ancladas, pies_anclados)
}

/// (v0.58) El hueco entre dos párrafos se cuenta una sola vez:
/// el después del primero se midió hasta la base de la primera
/// línea del segundo (despues_de), y el antes del segundo se suma
/// encima en el render — con un encabezado (antes de estilo 12/10/8)
/// el hueco salía 10 pt de más. Este post-pase descuenta del después
/// del primero el antes efectivo del segundo (explícito, o el del
/// estilo cuando no lo trae), sin bajar de 0. Solo después medido
/// (> 0; el −1.0 no medido no se toca) y solo fuera de panel (en
/// panel la recurrencia reescribe el después después de este pase).
fn descontar_antes_siguiente(bloques: &mut [(Bloque, f32)], es_panel: bool) {
    if es_panel {
        return;
    }
    for i in 1..bloques.len() {
        // (v0.77, R80) Solo se descuenta el antes EXPLÍCITO: el
        // escritor ya emite w:before explícito en todo párrafo de
        // flujo (0 si no se midió), así que el antes del estilo
        // de título ya no se suma en el render y descontarlo
        // acortaba el hueco medido 12/10/8 pt.
        let antes_sig = match &bloques[i].0 {
            Bloque::Parrafo {
                espacio_antes_pt, ..
            } => *espacio_antes_pt,
            _ => continue,
        };
        // (v0.86, R129) El descuento atraviesa portadores en
        // línea: título -> regla fina -> cuerpo pagaba el hueco
        // tres veces (después del título + caja del portador +
        // antes del cuerpo; artículo: hueco 31,4 pt rendido
        // 63,0). Qué pasa: el después del párrafo anterior se
        // midió hasta la base del texto siguiente, atravesando
        // el objeto intermedio; por qué: el flujo ya paga el
        // antes+alto del portador y el antes del siguiente, así
        // que el después se descuenta por todo eso. Guarda:
        // solo portadores bajos (reglas/líneas <=6 pt); con
        // objetos altos el después ya se midió hasta el objeto
        // y descontar regresaba informe 226->210. Sin
        // portador intermedio vale el descuento de siempre.
        let mut j = i - 1;
        let mut pago_portadores = 0.0f32;
        while j > 0 {
            match alto_en_linea(&bloques[j].0) {
                Some(alto) if alto <= 6.0 => {
                    let antes_portador = match &bloques[j].0 {
                        Bloque::Imagen { espacio_antes_pt, .. }
                        | Bloque::FilaImagenes { espacio_antes_pt, .. }
                        | Bloque::Dibujo { espacio_antes_pt, .. }
                        | Bloque::Forma { espacio_antes_pt, .. }
                        | Bloque::CuadroTexto { espacio_antes_pt, .. } => *espacio_antes_pt,
                        _ => 0.0,
                    };
                    pago_portadores += alto + antes_portador.max(0.0);
                    j -= 1;
                }
                _ => break,
            }
        }
        if antes_sig <= 0.0 && pago_portadores <= 0.0 {
            continue;
        }
        if let Bloque::Parrafo {
            espacio_despues_pt, ..
        } = &mut bloques[j].0
        {
            if *espacio_despues_pt > 0.0 {
                *espacio_despues_pt =
                    (*espacio_despues_pt - antes_sig - pago_portadores).max(0.0);
            }
        }
    }
}

/// Altura en el flujo de un bloque de imagen en línea (v0.58):
/// Imagen, FilaImagenes, y Dibujo/Forma NO anclados (un dibujo
/// vectorial rasterizado o una forma nativa en línea ocupan flujo
/// igual que una imagen; anclados flotan y no consumen flujo).
/// None si el bloque no es una imagen en línea.
fn alto_en_linea(b: &Bloque) -> Option<f32> {
    match b {
        Bloque::Imagen { alto_pt, .. } => Some(*alto_pt),
        Bloque::FilaImagenes { imagenes, .. } => Some(
            imagenes
                .iter()
                .map(|el| el.alto_pt())
                .fold(0.0f32, f32::max),
        ),
        Bloque::Dibujo {
            alto_pt,
            anclado: false,
            ..
        } => Some(*alto_pt),
        Bloque::Forma {
            alto_pt,
            anclado: false,
            ..
        } => Some(*alto_pt),
        // (v0.59, R7) Un cuadro de texto en línea ocupa su altura
        // en el flujo, como una forma en línea.
        Bloque::CuadroTexto {
            alto_pt,
            anclado: false,
            ..
        } => Some(*alto_pt),
        _ => None,
    }
}

/// Espacio antes de un bloque de imagen en línea, para escribirlo
/// (v0.58): el mismo conjunto que `alto_en_linea`. None si el
/// bloque no es una imagen en línea.
fn antes_en_linea_mut(b: &mut Bloque) -> Option<&mut f32> {
    match b {
        Bloque::Imagen {
            espacio_antes_pt, ..
        } => Some(espacio_antes_pt),
        Bloque::FilaImagenes {
            espacio_antes_pt, ..
        } => Some(espacio_antes_pt),
        Bloque::Dibujo {
            espacio_antes_pt,
            anclado: false,
            ..
        } => Some(espacio_antes_pt),
        Bloque::Forma {
            espacio_antes_pt,
            anclado: false,
            ..
        } => Some(espacio_antes_pt),
        // (v0.59, R7) Igual que Forma en línea.
        Bloque::CuadroTexto {
            espacio_antes_pt,
            anclado: false,
            ..
        } => Some(espacio_antes_pt),
        _ => None,
    }
}

/// Huecos verticales alrededor de imágenes (v0.19; v0.58: el hueco se
/// cuenta una sola vez). `es_panel` = la página es un panel impuesto:
/// en ese caso el después del párrafo lo reescribe después la
/// recurrencia del panel (`ajustar_pagina_panel`) y el antes de la
/// imagen no se descuenta aquí (el panel tiene su propia medición).
/// «Imagen» aquí es cualquier imagen en línea: Imagen, FilaImagenes,
/// Dibujo o Forma no anclados (v0.58: antes solo Imagen/FilaImagenes,
/// así que los dibujos rasterizados — la mayoría de las imágenes del
/// Chromium — nunca recibían antes y salían pegados).
fn espaciado_alrededor_imagenes(bloques: &mut [(Bloque, f32)], es_panel: bool) {
    for i in 1..bloques.len() {
        if !bloques[i].1.is_finite() || !bloques[i - 1].1.is_finite() {
            continue;
        }
        // Hueco ANTES de la imagen (bloque i es imagen en línea):
        // se escribe en la imagen.
        let antes_imagen = if alto_en_linea(&bloques[i].0).is_some() {
            match &bloques[i - 1].0 {
                Bloque::Parrafo {
                    fin: (y_fin, tam_fin),
                    espacio_despues_pt,
                    ..
                } if *y_fin > 0.0 => {
                    let hueco =
                        bloques[i].1 - (*y_fin + 0.212 * tam_fin.max(6.0));
                    // (v0.58) El hueco se cuenta una sola vez: el párrafo
                    // ya lleva un después medido hacia esta imagen (la
                    // regla del hueco-sobre-imagen lo topa en su parte
                    // superior), así que el antes de la imagen es el
                    // resto del hueco, no el hueco entero. Sin esto, el
                    // hueco se pagaba dos veces (después + antes): con un
                    // hueco real de 100 pt el Word ponía 30 + 100.
                    let ya_contado = if es_panel || *espacio_despues_pt <= 0.0 {
                        0.0
                    } else {
                        *espacio_despues_pt
                    };
                    redondear_espaciado_amplio(hueco - ya_contado)
                }
                Bloque::Tabla { medidas_fila, .. } => match medidas_fila.last() {
                    Some((y_fila, n_base, tam)) => {
                        let tam = tam.max(6.0);
                        let fondo = y_fila
                            + (*n_base as f32 - 1.0).max(0.0) * tam * 1.2
                            + tam
                            + 0.212 * tam;
                        redondear_espaciado_amplio(bloques[i].1 - fondo)
                    }
                    None => -1.0,
                },
                // (v0.58) Imagen tras imagen: el hueco entre dos
                // imágenes en línea nunca se medía (el antes de la
                // segunda quedaba en 0 y las imágenes salían pegadas
                // aunque en el PDF llevaran 10–27 pt entre medias).
                // El hueco es la parte superior de esta menos el fondo
                // de la anterior; la anterior no lleva después (el
                // párrafo de imagen escribe after=0), así que no hay
                // nada que descontar.
                prev if alto_en_linea(prev).is_some() => {
                    let alto_prev = alto_en_linea(prev).unwrap_or(0.0);
                    let hueco = bloques[i].1 - (bloques[i - 1].1 + alto_prev);
                    // (v0.84, R118) Hueco medido entre piezas en
                    // línea se paga una sola vez: qué pasa — la
                    // línea roja del demo quedaba pegada al cuadro
                    // (18,5 pt de aire en el PDF, 0 en el Word)
                    // porque R104 suprimía todo hueco <20 pt; por
                    // qué no se paga entero — la caja de línea del
                    // portador anterior ya rinde por encima del
                    // alto de la pieza (una pieza fina de 3 pt
                    // rinde ~12 de renglón) y pagarlo entero lo
                    // contaba dos veces (demo 3→4 pp medido). Se
                    // paga hueco − exceso del portador, solo si el
                    // hueco es separación real (≥12 pt; el pequeño
                    // ya lo rinde la caja), acotado a 6 pt por
                    // hueco: el resto ya lo rinde el flujo
                    // calibrado y pagarlo entero derramaba la
                    // página justa (demo 3→4 pp, medido; la
                    // compensación del después también se midió y
                    // regresaba informe 227→181 en sitio).
                    let exceso = (12.0 - alto_prev).clamp(1.0, 12.0);
                    // (v0.94, R147) Entre piezas ALTAS en línea
                    // (≥20 pt, figuras/paneles, no filetes) con
                    // hueco grande (≥24 pt) el tope de 6 pt de
                    // R118 dejaba las formas desplazadas hacia
                    // arriba y el hueco se compensaba después:
                    // el portador de una pieza alta rinde su
                    // alto, no un renglón, así que el hueco se
                    // paga entero menos el exceso. El filete
                    // fino del demo (3 pt, hueco 18,5) sigue con
                    // el tope medido de R118.
                    let alto_actual = alto_en_linea(&bloques[i].0).unwrap_or(0.0);
                    if hueco < 12.0 || hueco - exceso <= 1.0 {
                        -1.0
                    } else if alto_prev >= 20.0 && alto_actual >= 20.0 && hueco >= 24.0 {
                        redondear_espaciado_amplio(hueco - exceso)
                    } else {
                        redondear_espaciado_amplio((hueco - exceso).min(6.0))
                    }
                }
                _ => -1.0,
            }
        } else {
            -1.0
        };
        if antes_imagen > 0.0 {
            // (v0.84, R118) El antes es el mayor candidato medido
            // entre pasadas: la primera pasada puede ver un
            // predecesor en línea con hueco corto y fijar un antes
            // que la segunda, ya ordenada, mide mayor contra el
            // párrafo anterior (informe: 4 fijado, 17 medido).
            let mut aumento = 0.0f32;
            if let Some(a) = antes_en_linea_mut(&mut bloques[i].0) {
                if antes_imagen > *a {
                    aumento = antes_imagen - *a;
                    *a = antes_imagen;
                }
            }
        }
        // Hueco ANTES del párrafo que sigue a una imagen (bloque i
        // es párrafo, i-1 es imagen en línea): se escribe en el párrafo.
        let antes_parrafo = match &bloques[i].0 {
            Bloque::Parrafo {
                corridas,
                espacio_antes_pt,
                ..
            } if *espacio_antes_pt == 0.0 => {
                match alto_en_linea(&bloques[i - 1].0) {
                    Some(alto) => {
                        let tam = corridas
                            .iter()
                            .map(|c| c.tamano)
                            .fold(0.0f32, f32::max);
                        redondear_espaciado_amplio(
                            bloques[i].1 - (bloques[i - 1].1 + alto) - 0.905 * tam.max(6.0),
                        )
                    }
                    None => -1.0,
                }
            }
            _ => -1.0,
        };
        if antes_parrafo > 0.0 {
            if let Bloque::Parrafo {
                espacio_antes_pt, ..
            } = &mut bloques[i].0
            {
                if *espacio_antes_pt == 0.0 {
                    *espacio_antes_pt = antes_parrafo;
                }
            }
        }
    }
}

/// (v0.80, R105) El hueco de una figura se paga una sola vez:
/// qué pasa — el espaciador que reserva una racha anclada mide
/// hasta el bloque siguiente (`y_siguiente − y_racha`), pero ese
/// intervalo ya lo paga el flujo cuando la misma región también
/// sale como tabla, imagen en línea, etiquetas o texto en
/// columnas (los bordes de celda anclados reservaban 161 pt
/// sobre una tabla que ya pagaba 134; un rótulo de 8 pt dentro
/// de una figura reservaba 294 pt hasta el sello siguiente);
/// por qué importa — la región se pagaba dos o tres veces y el
/// documento crecía ~10 páginas sin contenido nuevo. Regla: el
/// espaciador de una racha anclada se reduce en la altura de
/// flujo ya pagada por bloques cuyo intervalo del PDF solapa el
/// intervalo reservado [y−alto, y]. Guardas: solo espaciadores
/// tras portador anclado (los de capítulo/pie colocan, no
/// reservan figura), alto ≥40 pt, pagado ≥10 pt, y nunca en
/// página de diagrama (allí el espaciador es el mecanismo de
/// correspondencia de la lámina) ni en panel impuesto.
fn altura_flujo_pagada(b: &Bloque, y: f32) -> Option<(f32, f32, f32)> {
    match b {
        Bloque::Parrafo {
            corridas,
            espacio_antes_pt,
            espacio_despues_pt,
            fin,
            paso_linea_pt,
            ..
        } => {
            let sz = corridas.iter().map(|c| c.tamano).fold(0.0f32, f32::max);
            // Solo etiquetas y pies (letra menor que el cuerpo)
            // representan la figura en el flujo; el texto de cuerpo
            // fluye al lado, en columnas, y su altura no paga el
            // hueco de la figura.
            if sz <= 0.0 || sz >= 10.0 || corridas.iter().all(|c| c.texto.trim().is_empty()) {
                return None;
            }
            let paso = if *paso_linea_pt > 0.0 {
                *paso_linea_pt
            } else {
                1.2 * sz
            };
            let n = if fin.0 > y {
                ((fin.0 - y) / paso).round() + 1.0
            } else {
                1.0
            };
            let alto = espacio_antes_pt.max(0.0)
                + n.max(1.0) * paso
                + espacio_despues_pt.max(0.0);
            let y1 = if fin.0 > 0.0 { fin.0 + 0.3 * sz } else { y + 0.3 * sz };
            Some((alto, y - sz, y1))
        }
        Bloque::Imagen {
            alto_pt,
            espacio_antes_pt,
            ..
        } => Some((espacio_antes_pt.max(0.0) + *alto_pt, y, y + *alto_pt)),
        Bloque::FilaImagenes {
            imagenes,
            espacio_antes_pt,
            ..
        } => {
            let alto = imagenes.iter().map(|e| e.alto_pt()).fold(0.0f32, f32::max);
            Some((espacio_antes_pt.max(0.0) + alto, y, y + alto))
        }
        Bloque::Tabla {
            medidas_fila,
            relleno_vertical_pt,
            ..
        } => {
            let alto = altura_tabla_flujo(medidas_fila, *relleno_vertical_pt);
            let y1 = medidas_fila
                .last()
                .map(|(yf, _, tam)| yf + tam)
                .unwrap_or(y + alto);
            Some((alto, y, y1.max(y)))
        }
        Bloque::Forma {
            alto_pt,
            anclado: false,
            espacio_antes_pt,
            ..
        }
        | Bloque::Dibujo {
            alto_pt,
            anclado: false,
            espacio_antes_pt,
            ..
        }
        | Bloque::CuadroTexto {
            alto_pt,
            anclado: false,
            espacio_antes_pt,
            ..
        } => Some((espacio_antes_pt.max(0.0) + *alto_pt, y, y + *alto_pt)),
        _ => None,
    }
}

fn descontar_hueco_ya_pagado(bloques: &mut [(Bloque, f32)]) -> usize {
    fn es_portador(b: &Bloque) -> bool {
        matches!(
            b,
            Bloque::Forma { anclado: true, .. }
                | Bloque::Dibujo { anclado: true, .. }
                | Bloque::ImagenAnclada { .. }
                | Bloque::CuadroTexto { anclado: true, .. }
        )
    }
    let mut reducidos = 0usize;
    let mut intervalos: Vec<(f32, f32)> = Vec::new();
    for i in 0..bloques.len() {
        let (alto, y) = match &bloques[i].0 {
            // Solo espaciadores grandes: los pequeños ya los
            // ajusta VERA en su reinterpretación y tocarlos antes
            // cambia su decisión a peor (medido: orden del
            // artículo 84,1→81,8 con espaciadores de 27 pt).
            // (v0.82) Extender a ≥10 solo con pago de imagen en
            // línea se midió y se rechazó: pesado sin ganancia de
            // páginas (37→37) y orden 68,2→67,9, presentes
            // 91,2→91,1.
            Bloque::Espaciador { alto_pt } if *alto_pt >= 40.0 => (*alto_pt, bloques[i].1),
            _ => continue,
        };
        if i == 0 || !es_portador(&bloques[i - 1].0) {
            continue;
        }
        let (lo, hi) = (y - alto, y);
        intervalos.push((lo, hi));
        let mut pagado = 0.0f32;
        for (j, (b, yb)) in bloques.iter().enumerate() {
            if j == i {
                continue;
            }
            if let Some((alto_flujo, y0, y1)) = altura_flujo_pagada(b, *yb) {
                let solape = (hi.min(y1) - lo.max(y0)).max(0.0);
                if solape > 3.0 {
                    if std::env::var_os("NWISH_DEBUG_BLOQUES").is_some() {
                        eprintln!("[r105]   paga #{j} flujo={alto_flujo:.1} intervalo=[{y0:.0},{y1:.0}] solape={solape:.1}");
                    }
                    pagado += alto_flujo.min(solape);
                }
            }
        }
        if std::env::var_os("NWISH_DEBUG_BLOQUES").is_some() && pagado > 0.0 {
            eprintln!("[r105] esp#{i} alto={alto:.1} intervalo=[{lo:.0},{hi:.0}] pagado={pagado:.1}");
        }
        if pagado >= 10.0 {
            let nuevo = (alto - pagado).max(0.0);
            if nuevo < alto - 5.0 {
                if let Bloque::Espaciador { alto_pt } = &mut bloques[i].0 {
                    *alto_pt = nuevo;
                }
                reducidos += 1;
            }
        }
    }
    // (v0.80, R106) Etiqueta dentro de la región ya reservada:
    // su después medido es el hueco hasta la siguiente etiqueta
    // o pie dentro de la figura, y ese hueco ya lo reserva el
    // espaciador; pagarlo además en flujo infla la región. Se
    // acota a 7 pt solo si la etiqueta (letra menor que el
    // cuerpo) cae dentro de un intervalo reservado. Fuera de
    // una región reservada el después es separación real y no
    // se toca (acotar en global regresaba el orden del
    // artículo: 84,1→80,0 medido en XML).
    for (b, y) in bloques.iter_mut() {
        if let Bloque::Parrafo {
            corridas,
            espacio_despues_pt,
            ..
        } = b
        {
            let sz = corridas.iter().map(|c| c.tamano).fold(0.0f32, f32::max);
            if sz > 0.0
                && sz < 10.0
                && *espacio_despues_pt > 7.0
                && intervalos.iter().any(|(lo, hi)| *y >= *lo && *y <= *hi)
            {
                *espacio_despues_pt = 7.0;
                reducidos += 1;
            }
        }
    }
    reducidos
}


/// (v0.81, R111) Doble paga espaciador+antes en columnas: qué
/// pasa — un espaciador de reserva y el «antes» medido del párrafo
/// siguiente pagan dos veces el mismo hueco (artículo: espaciador
/// 84,5 + antes 72 sobre un hueco real de ~16 pt entre el fondo
/// del párrafo anterior y la parte alta del siguiente; la columna
/// se infla ~150 pt y el equilibrado derrama la página). Por qué:
/// el espaciador se crea contra la geometría absoluta y el antes
/// contra el hueco entre párrafos, sin verse. Regla: en región de
/// columnas, si espaciador (≥20) y antes (≥20) del párrafo
/// siguiente suman más que el hueco medido +10, se topa la suma al
/// hueco (primero el antes, luego el espaciador). Guardas: bloque
/// de flujo anterior es párrafo (no tabla/imagen, cuya reserva sí
/// es figura), espaciador pegado en y al párrafo.
fn topar_doble_paga_columnas(bloques: &mut [(Bloque, f32)]) -> usize {
    let mut topados = 0usize;
    let mut en_columnas = false;
    let mut prev_parrafo: Option<(f32, f32)> = None; // (fondo, despues)
    let mut i = 0usize;
    while i < bloques.len() {
        match &bloques[i].0 {
            Bloque::CambioColumnas { num, .. } => {
                en_columnas = *num >= 2;
                prev_parrafo = None;
            }
            Bloque::Parrafo { fin, espacio_despues_pt, .. } => {
                prev_parrafo = Some((fin.0.max(bloques[i].1), espacio_despues_pt.max(0.0)));
            }
            Bloque::Espaciador { alto_pt } if en_columnas && *alto_pt >= 20.0 => {
                if let (Some((fondo_prev, despues_prev)), Some((sig, y_sig))) =
                    (prev_parrafo, bloques.get(i + 1))
                {
                    if let Bloque::Parrafo { corridas, espacio_antes_pt, .. } = sig {
                        let tam = corridas.iter().map(|c| c.tamano).fold(0.0f32, f32::max);
                        let hueco = (y_sig - 0.9 * tam - fondo_prev).max(0.0);
                        let total = *alto_pt + espacio_antes_pt.max(0.0) + despues_prev;
                        if *espacio_antes_pt >= 20.0
                            && (bloques[i].1 - y_sig).abs() <= 6.0
                            && total > hueco + 10.0
                        {
                            let mut exceso = total - hueco;
                            if let Bloque::Parrafo { espacio_antes_pt, .. } =
                                &mut bloques[i + 1].0
                            {
                                let quita = exceso.min(*espacio_antes_pt);
                                *espacio_antes_pt -= quita;
                                exceso -= quita;
                            }
                            if exceso > 0.0 {
                                if let Bloque::Espaciador { alto_pt } = &mut bloques[i].0 {
                                    *alto_pt = (*alto_pt - exceso).max(0.0);
                                }
                            }
                            topados += 1;
                        }
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    topados
}

// (v0.41) Este grupo vive ahora en `crate::reconstruccion_parrafos`.

// (v0.41) Este grupo vive ahora en `crate::reconstruccion_parrafos`.

// (v0.41) Este grupo vive ahora en `crate::reconstruccion_tablas`.

/// ¿Forman estas líneas un bloque de dos columnas (p. ej. firmas)?
/// Cada línea debe tener exactamente 2 segmentos y debe existir un
/// canal vertical que separe la izquierda de la derecha en todas
/// ellas. Devuelve el canal (fin máximo de la izquierda, inicio mínimo
/// de la derecha).
pub(crate) fn canal_dos_columnas(lineas: &[Linea], config: &Config) -> Option<(f32, f32)> {
    if lineas.len() < 2 {
        return None;
    }
    let mut fin_izq = f32::NEG_INFINITY;
    let mut inicio_der = f32::INFINITY;
    for linea in lineas {
        let segs = segmentos_de_linea(linea, config.hueco_segmento_min_pt);
        if segs.len() != 2 {
            return None;
        }
        let fin_izq_linea = segs[0]
            .1
            .iter()
            .map(|f| f.x + f.ancho)
            .fold(0.0f32, f32::max);
        let inicio_der_linea = segs[1].0;
        fin_izq = fin_izq.max(fin_izq_linea);
        inicio_der = inicio_der.min(inicio_der_linea);
    }
    if fin_izq < inicio_der {
        Some((fin_izq, inicio_der))
    } else {
        None
    }
}

/// PNG de 1×1 píxel de un color sólido: la imagen de fondo de color
/// del encabezado es un PNG 1×1 estirado a la página (el anclado del
/// encabezado lo estira a su rectángulo, como con las imágenes).
fn png_color_solido(color: (u8, u8, u8)) -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, 1, 1);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().expect("cabecera PNG 1x1");
        w.write_image_data(&[color.0, color.1, color.2])
            .expect("datos PNG 1x1");
    }
    buf
}

/// Fondo de color sólido de una página: el rectángulo de color que
/// cubre (casi) toda la página, si lo hay. Devuelve
/// (color, x0, y0, ancho, alto) en puntos, origen arriba-izquierda.
/// Solo si no hay ya un fondo de imagen en la página, si la página
/// no es la portada (que ya lleva su imagen a sangre) y si ninguna
/// imagen de página completa tapa el color: el fondo no debe
/// duplicarse ni quedar escondido. Los blancos no se registran como
/// rellenos en la extracción, así que una página blanca no trae un
/// fondo inventado; los casi blancos tampoco se convierten.
fn fondo_color_pagina(
    pagina: &crate::pdf_entrada::PaginaExtraida,
    tiene_fondo_imagen: bool,
    es_portada_pagina: bool,
) -> Option<((u8, u8, u8), f32, f32, f32, f32)> {
    if tiene_fondo_imagen || es_portada_pagina {
        return None;
    }
    let (ancho, alto) = (pagina.ancho_efectivo(), pagina.alto_efectivo());
    // Una imagen de página completa tapa el color: no se vería.
    if pagina.imagenes.iter().any(|img| {
        img.ancho_pt >= 0.8 * ancho && img.alto_pt >= 0.8 * alto
    }) {
        return None;
    }
    let mut mejor: Option<((u8, u8, u8), f32, f32, f32, f32)> = None;
    let mut mejor_area = 0.0f32;
    for r in &pagina.rellenos {
        let (w, h) = (r.x1 - r.x0, r.y1 - r.y0);
        if w < 0.8 * ancho || h < 0.8 * alto {
            continue;
        }
        if r.x0 > 0.1 * ancho || r.y0 > 0.1 * alto {
            continue;
        }
        if r.color.0 >= 240 && r.color.1 >= 240 && r.color.2 >= 240 {
            continue;
        }
        let area = w * h;
        if area > mejor_area {
            mejor_area = area;
            mejor = Some((r.color, r.x0, r.y0, w, h));
        }
    }
    mejor
}

/// Clave de un fondo de color para comparar fondos entre páginas
/// (cambio de fondo = sección nueva).
fn clave_fondo_color(f: &((u8, u8, u8), f32, f32, f32, f32)) -> String {
    format!(
        "c{:02X}{:02X}{:02X}@{:.0},{:.0},{:.0}x{:.0}",
        f.0 .0, f.0 .1, f.0 .2, f.1, f.2, f.3, f.4
    )
}

/// ¿Es esta página una diapositiva? Una diapositiva es apaisada y
/// ancha (16:9 o similar: proporción ≥ 1.6, que deja fuera Carta y
/// A4 apaisados) y trae fondo de página completa (un relleno sólido
/// o una imagen que cubra ≥80% de la página). Un informe apaisado
/// no cumple lo segundo, así que no se confunde con una diapositiva.
/// Las diapositivas no se reconstruyen como documento fluido con
/// tablas: cada caja de texto es su propio bloque (ver sin_tablas
/// en `reconstruir_pagina`) y las imágenes de una misma banda
/// comparten párrafo.
fn es_diapositiva(pagina: &crate::pdf_entrada::PaginaExtraida) -> bool {
    let (ancho, alto) = (pagina.ancho_efectivo(), pagina.alto_efectivo());
    if ancho <= 0.0 || alto <= 0.0 || ancho / alto < 1.6 {
        return false;
    }
    // Fondo de página completa: un rectángulo que cubre la página
    // (de cualquier color, blanco incluido: PowerPoint dibuja el
    // fondo de la diapositiva como un rectángulo, y los blancos no se
    // registran en `rellenos`) o una imagen de página completa.
    let fondo_pagina = pagina.fondo_pagina_completa
        || pagina.imagenes.iter().any(|img| {
            img.ancho_pt >= 0.8 * ancho && img.alto_pt >= 0.8 * alto
        });
    fondo_pagina
}

/// ¿Es esta caja de color una tarjeta (caja detrás de un texto)?
/// (v0.43, punto 6b; generalizada en v0.46 a rectángulos sólidos)
/// REGLA GENERAL: una caja de color pintada como rectángulo, con
/// texto encima, sale como forma anclada detrás del texto en su
/// caja medida, no como sombreado de párrafo a todo lo ancho (la
/// portada del Cosmos: la caja de ~150 pt del título salía como
/// sombreado gris claro C9CCCE a todo lo ancho del párrafo).
/// Guardas (todas generales, ninguna de un documento): al menos
/// 8×4 pt (una caja menor es un filete); no cubre ≥80% de la
/// página en ambas dimensiones (eso es el fondo de la página);
/// al menos un centro de fragmento cae dentro (la tarjeta lleva
/// texto encima); no contiene a una imagen con área ≤1,5× la suya
/// (entonces es el respaldo o el marco de esa foto, misma regla
/// que `es_marco_imagen`). El degradado añade una guarda propia
/// (ver `es_tarjeta_degradado`): ningún rectángulo sólido cubre
/// ≥80% de la caja (el sólido ya sale como forma y duplicaría
/// la caja).
fn es_tarjeta_caja(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    centros_fragmento: &[(f32, f32)],
    imagenes: &[(f32, f32, f32, f32)],
    ancho_pagina: f32,
    alto_pagina: f32,
) -> bool {
    let (ancho, alto) = (x1 - x0, y1 - y0);
    if ancho < 8.0 || alto < 4.0 {
        return false;
    }
    if ancho >= 0.8 * ancho_pagina && alto >= 0.8 * alto_pagina {
        return false;
    }
    let area = ancho * alto;
    if !centros_fragmento
        .iter()
        .any(|(cx, cy)| *cx >= x0 && *cx <= x1 && *cy >= y0 && *cy <= y1)
    {
        return false;
    }
    // Una imagen contenida en la caja, y no mucho menor que ella,
    // es su contenido: la caja es su respaldo o marco (misma regla
    // que `es_marco_imagen` en bloque_dibujo).
    for (ix0, iy0, ix1, iy1) in imagenes {
        if x0 <= *ix0 + 2.0
            && y0 <= *iy0 + 2.0
            && x1 >= *ix1 - 2.0
            && y1 >= *iy1 - 2.0
            && area <= 1.5 * (ix1 - ix0) * (iy1 - iy0)
        {
            return false;
        }
    }
    true
}

/// ¿Es este degradado una tarjeta? (v0.43, punto 6b) La caja de
/// color que el PDF pone detrás de un texto (ver `es_tarjeta_caja`)
/// sale como forma anclada detrás del texto en su caja medida.
/// Guarda propia: ningún rectángulo sólido cubre ≥80% de la caja
/// (el sólido ya sale como forma por `bloque_dibujo` y duplicaría
/// la caja).
pub(crate) fn es_tarjeta_degradado(
    d: &crate::pdf_entrada::Degradado,
    centros_fragmento: &[(f32, f32)],
    rellenos: &[crate::pdf_entrada::Relleno],
    imagenes: &[(f32, f32, f32, f32)],
    ancho_pagina: f32,
    alto_pagina: f32,
) -> bool {
    let (x0, y0, x1, y1) = (d.x0, d.y0, d.x1, d.y1);
    if !es_tarjeta_caja(
        x0,
        y0,
        x1,
        y1,
        centros_fragmento,
        imagenes,
        ancho_pagina,
        alto_pagina,
    ) {
        return false;
    }
    let area = (x1 - x0) * (y1 - y0);
    // Un relleno sólido que cubra casi todo el degradado ya sale
    // como forma (bloque_dibujo) y duplicaría la caja.
    for r in rellenos {
        let (rx0, ry0, rx1, ry1) =
            crate::reconstruccion_tablas::rect_pintado_relleno(r);
        let ix0 = rx0.max(x0);
        let ix1 = rx1.min(x1);
        let iy0 = ry0.max(y0);
        let iy1 = ry1.min(y1);
        if ix1 > ix0 && iy1 > iy0 && (ix1 - ix0) * (iy1 - iy0) >= 0.8 * area {
            return false;
        }
    }
    true
}

/// ¿Es este rectángulo sólido una tarjeta? (v0.46, WF) Generaliza
/// `es_tarjeta_degradado` a los `re` sólidos: las cajas de color
/// detrás de un texto se pintan igual con un degradado que con un
/// rectángulo sólido (la portada del Cosmos: la caja gris C9CCCE
/// del título es un `re` sólido, no un degradado, y salía como
/// sombreado gris a todo lo ancho del párrafo en vez de como su
/// caja medida). Las guardas son las de `es_tarjeta_caja`, sin la
/// del relleno sólido (este rectángulo ES el sólido).
pub(crate) fn es_tarjeta_relleno(
    r: &crate::pdf_entrada::Relleno,
    centros_fragmento: &[(f32, f32)],
    imagenes: &[(f32, f32, f32, f32)],
    ancho_pagina: f32,
    alto_pagina: f32,
) -> bool {
    let (x0, y0, x1, y1) = crate::reconstruccion_tablas::rect_pintado_relleno(r);
    es_tarjeta_caja(
        x0,
        y0,
        x1,
        y1,
        centros_fragmento,
        imagenes,
        ancho_pagina,
        alto_pagina,
    )
}

/// Contexto común de las tarjetas de una página: centros de los
/// fragmentos, cajas de las imágenes y tamaño efectivo de la página.
fn contexto_tarjetas(
    pagina: &crate::pdf_entrada::PaginaExtraida,
) -> (Vec<(f32, f32)>, Vec<(f32, f32, f32, f32)>, f32, f32) {
    let centros: Vec<(f32, f32)> = pagina
        .fragmentos
        .iter()
        .map(|f| (f.x + f.ancho / 2.0, f.y - f.tamano / 2.0))
        .collect();
    let imagenes: Vec<(f32, f32, f32, f32)> = pagina
        .imagenes
        .iter()
        .map(|img| crate::reconstruccion_tablas::rect_pintado_imagen(img))
        .collect();
    let (ancho_pag, alto_pag) = (pagina.ancho_efectivo(), pagina.alto_efectivo());
    (centros, imagenes, ancho_pag, alto_pag)
}

/// La forma anclada detrás del texto de una tarjeta: rectángulo
/// con su color, anclado en su caja medida y detrás del texto
/// (behindDoc=1), con posición absoluta de diapositiva (no viaja
/// con su grupo). Devuelve el bloque con su y.
fn bloque_tarjeta(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    color: (u8, u8, u8),
) -> (Bloque, f32) {
    (
        Bloque::Forma {
            forma: crate::pdf_entrada::FormaNativa::Rectangulo,
            x_pt: x0,
            y_pt: y0,
            ancho_pt: x1 - x0,
            alto_pt: y1 - y0,
            grosor_pt: 0.0,
            color_trazo: (0, 0, 0),
            color_relleno: Some(color),
            con_trazo: false,
            anclado: true,
            detras: true,
            rect_original: None,
            polilineas: vec![],
            // Forma de fondo de diapositiva: queda anclada a página.
            ancla_parrafo: false,
            espacio_antes_pt: 0.0,
            texto_dentro: Vec::new(),
            de_racimo: false,
        punteado: None,
        },
        y0,
    )
}

/// Formas ancladas detrás del texto para las tarjetas de una página
/// (v0.43, punto 6b; v0.46, WF para los rectángulos sólidos): cada
/// degradado y cada `re` sólido que es una tarjeta (ver
/// `es_tarjeta_degradado` y `es_tarjeta_relleno`) sale como
/// rectángulo con su color, anclado en su caja medida y detrás del
/// texto (behindDoc=1). Solo en diapositivas: en páginas normales
/// una forma anclada detrás de un párrafo fluido se separaría de
/// su texto si el flujo se reordena, y ahí la caja sigue como
/// sombreado de párrafo. Un rectángulo sólido que ya sobrevive
/// como dibujo vectorial con la misma caja y color no se duplica:
/// ese dibujo sale como forma por `bloque_dibujo`. Devuelve las
/// dos listas (degradados, rellenos) con su y, para insertarlas
/// en la página en ese orden.
fn formas_tarjeta(
    pagina: &crate::pdf_entrada::PaginaExtraida,
    diapositiva: bool,
) -> (Vec<(Bloque, f32)>, Vec<(Bloque, f32)>) {
    if !diapositiva {
        return (Vec::new(), Vec::new());
    }
    let (centros, imagenes, ancho_pag, alto_pag) = contexto_tarjetas(pagina);
    let mut degradados = Vec::new();
    for d in &pagina.degradados {
        if !es_tarjeta_degradado(
            d,
            &centros,
            &pagina.rellenos,
            &imagenes,
            ancho_pag,
            alto_pag,
        ) {
            continue;
        }
        degradados.push(bloque_tarjeta(d.x0, d.y0, d.x1, d.y1, d.color));
    }
    let mut rellenos = Vec::new();
    for r in &pagina.rellenos {
        if !es_tarjeta_relleno(r, &centros, &imagenes, ancho_pag, alto_pag) {
            continue;
        }
        let (x0, y0, x1, y1) =
            crate::reconstruccion_tablas::rect_pintado_relleno(r);
        // El mismo rectángulo como dibujo ya sale como forma.
        let duplicado = pagina.dibujos.iter().any(|d| {
            d.forma == Some(crate::pdf_entrada::FormaNativa::Rectangulo)
                && d.color_relleno == Some(r.color)
                && (d.x - x0).abs() <= 2.0
                && (d.y - y0).abs() <= 2.0
                && (d.x + d.ancho_pt - x1).abs() <= 2.0
                && (d.y + d.alto_pt - y1).abs() <= 2.0
        });
        if duplicado {
            continue;
        }
        rellenos.push(bloque_tarjeta(x0, y0, x1, y1, r.color));
    }
    (degradados, rellenos)
}

/// Inserta las formas de tarjeta de una lista en la página, por
/// su y, guardando sus cajas para el post-pase de texto claro y
/// contándolas en el reporte. Lo comparten las tarjetas de
/// degradado y las de rectángulo sólido (mismo orden que antes:
/// primero degradados, luego rellenos).
fn insertar_tarjetas(
    bloques_pagina: &mut Vec<(Bloque, f32)>,
    formas: Vec<(Bloque, f32)>,
    contador: &mut usize,
    cajas: &mut Vec<(f32, f32, f32, f32)>,
) {
    for (bloque, y_tarjeta) in formas {
        if let Bloque::Forma {
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
            ..
        } = &bloque
        {
            cajas.push((*x_pt, *y_pt, *x_pt + *ancho_pt, *y_pt + *alto_pt));
        }
        *contador += 1;
        let pos = bloques_pagina
            .iter()
            .position(|(_, y)| *y > y_tarjeta)
            .unwrap_or(bloques_pagina.len());
        bloques_pagina.insert(pos, (bloque, y_tarjeta));
    }
}

/// ¿Es esta regla horizontal el borde inferior de un título? (v0.37,
/// Planetas: la regla bajo cada título de planeta no aparecía en el
/// Word; el original la trae como borde de párrafo y el motor la
/// perdía entre las reglas de la página.)
///
/// Guardas (diseñadas en la auditoría; no relajarlas):
/// - LARGA: cubre casi todo el ancho del texto (al menos el 85% y
///   pegada a sus bordes): un subrayado de palabra es corto.
/// - JUSTO DEBAJO: entre 2 pt y 1,5× el tamaño del título por debajo
///   de su última baseline (por debajo de los descendentes, sin
///   llegar al bloque siguiente).
/// - SIN CRUCES: ninguna regla vertical la cruza (una regla cruzada
///   por verticales es un borde de tabla, no un subrayado de título).
/// La guarda de tabla (no caer dentro de ninguna tabla) y la de
/// bloque siguiente van en `marcar_bordes_titulo`, que conoce los
/// bloques de la página.
pub(crate) fn regla_es_borde_titulo(
    regla: &ReglaHorizontal,
    titulo_y: f32,
    titulo_tamano: f32,
    texto_x0: f32,
    texto_x1: f32,
    reglas_v: &[ReglaVertical],
) -> bool {
    let hueco = regla.y - titulo_y;
    if hueco < 2.0 || hueco > 1.5 * titulo_tamano.max(6.0) {
        return false;
    }
    let ancho_texto = (texto_x1 - texto_x0).max(1.0);
    if regla.x1 - regla.x0 < 0.85 * ancho_texto {
        return false;
    }
    if regla.x0 > texto_x0 + 10.0 || regla.x1 < texto_x1 - 10.0 {
        return false;
    }
    for v in reglas_v {
        if v.x >= regla.x0 - 1.0
            && v.x <= regla.x1 + 1.0
            && v.y0 <= regla.y + 1.0
            && v.y1 >= regla.y - 1.0
        {
            return false;
        }
    }
    true
}

/// Post-pase de página (v0.37): marca con borde inferior los títulos
/// que traen una regla horizontal larga justo debajo en el PDF.
/// Devuelve cuántos títulos se marcaron. Solo párrafos de título
/// (Heading 1/2/3) con texto; el resto no se toca.
fn marcar_bordes_titulo(
    bloques: &mut [(Bloque, f32)],
    lineas: &[Linea],
    reglas: &[ReglaHorizontal],
    reglas_v: &[ReglaVertical],
    alto_pagina: f32,
) -> usize {
    if reglas.is_empty() || bloques.is_empty() {
        return 0;
    }
    // Ancho del texto de la página: extremos del texto (no de las
    // imágenes: una foto a sangre no es el ancho del texto).
    let mut texto_x0 = f32::INFINITY;
    let mut texto_x1 = 0.0f32;
    for l in lineas {
        for f in &l.fragmentos {
            texto_x0 = texto_x0.min(f.x);
            texto_x1 = texto_x1.max(f.x + f.ancho);
        }
    }
    if !texto_x0.is_finite() || texto_x1 <= texto_x0 {
        return 0;
    }
    // Huecos verticales de las tablas: [primera baseline - 6, y del
    // bloque siguiente). Una regla dentro es borde de tabla, no de
    // título (el -6 cubre su borde superior, que va por encima de la
    // primera baseline).
    let mut huecos_tabla: Vec<(f32, f32)> = Vec::new();
    for (k, (b, y)) in bloques.iter().enumerate() {
        if !matches!(b, Bloque::Tabla { .. }) {
            continue;
        }
        let y_fin = bloques
            .iter()
            .skip(k + 1)
            .map(|(_, y2)| *y2)
            .filter(|y2| *y2 > *y)
            .fold(f32::INFINITY, f32::min);
        let y_fin = if y_fin.is_finite() {
            y_fin
        } else {
            alto_pagina
        };
        huecos_tabla.push((y - 6.0, y_fin));
    }
    let mut marcados = 0usize;
    for k in 0..bloques.len() {
        let (fin_y, fin_tam, es_titulo, tiene_texto) = match &bloques[k].0 {
            Bloque::Parrafo {
                estilo,
                fin,
                corridas,
                ..
            } => (
                fin.0,
                fin.1,
                *estilo != Estilo::Normal,
                corridas
                    .iter()
                    .any(|c| c.texto.chars().any(|ch| ch.is_alphanumeric())),
            ),
            _ => continue,
        };
        if !es_titulo || !tiene_texto || fin_tam <= 0.0 {
            continue;
        }
        // El bloque siguiente tras el título: la regla debe quedar
        // por encima de él (si no, no es del título).
        let y_siguiente = bloques
            .iter()
            .skip(k + 1)
            .map(|(_, y2)| *y2)
            .filter(|y2| *y2 > fin_y + 0.5)
            .fold(f32::INFINITY, f32::min);
        let y_siguiente = if y_siguiente.is_finite() {
            y_siguiente
        } else {
            alto_pagina
        };
        for regla in reglas {
            if regla.y >= y_siguiente {
                continue;
            }
            if huecos_tabla
                .iter()
                .any(|(a, b)| regla.y >= *a && regla.y < *b)
            {
                continue;
            }
            if regla_es_borde_titulo(regla, fin_y, fin_tam, texto_x0, texto_x1, reglas_v)
            {
                if let Bloque::Parrafo {
                    borde_inferior, ..
                } = &mut bloques[k].0
                {
                    if borde_inferior.is_none() {
                        *borde_inferior = Some(((0, 0, 0), 0.75));
                        marcados += 1;
                    }
                }
                break;
            }
        }
    }
    marcados
}

/// (v0.76, R78) Una sola línea bajo el título: qué pasa — el
/// título con regla salía con el borde de párrafo (w:pBdr) Y con
/// la línea dibujada del PDF como forma en línea (doble línea,
/// 8 en el árbol); por qué importa — además el después medido
/// del título (30 pt) era el hueco hasta el contenido pasando
/// por la línea, no el hueco título→línea (12,8 pt), y el flujo
/// empujaba el diagrama. Si bajo un título con borde hay una
/// forma fina y ancha en la ventana de la regla, se retira la
/// forma dibujada (queda el borde, una sola línea) y el después
/// del título se topa al hueco medido título→regla.
fn quitar_linea_dibujada_titulo(bloques: &mut Vec<(Bloque, f32)>) -> usize {
    let mut quitar: Vec<usize> = Vec::new();
    for k in 0..bloques.len() {
        let (fin_y, fin_tam) = match &bloques[k].0 {
            Bloque::Parrafo {
                estilo,
                fin,
                borde_inferior: Some(_),
                ..
            } if *estilo != Estilo::Normal && fin.1 > 0.0 => (fin.0, fin.1),
            _ => continue,
        };
        for j in 0..bloques.len() {
            if j == k {
                continue;
            }
            if let Bloque::Forma {
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                grosor_pt,
                color_trazo,
                color_relleno,
                con_trazo,
                texto_dentro,
                de_racimo,
                ..
            } = &bloques[j].0
            {
                // (v0.77, R83) Color/grosor medidos de la línea que
                // se retira: relleno si la línea es un rectángulo
                // relleno (la dorada de la lámina, 2,2 pt de alto),
                // si no el trazo con su grosor.
                let borde_medido = match color_relleno {
                    Some(c) => (*c, *alto_pt),
                    None if *con_trazo => (*color_trazo, *grosor_pt),
                    None => ((0, 0, 0), 0.75),
                };
                let hueco = *y_pt - fin_y;
                if *alto_pt <= 4.0
                    && *ancho_pt >= 200.0
                    && texto_dentro.is_empty()
                    && !*de_racimo
                    && hueco >= 2.0
                    && hueco <= 1.5 * fin_tam.max(6.0)
                    && *x_pt <= 80.0
                {
                    quitar.push(j);
                    if let Bloque::Parrafo {
                        espacio_despues_pt,
                        borde_inferior,
                        ..
                    } = &mut bloques[k].0
                    {
                        *borde_inferior = Some(borde_medido);
                        if *espacio_despues_pt > hueco {
                            *espacio_despues_pt = hueco;
                        }
                    }
                    break;
                }
            }
        }
    }
    quitar.sort_unstable();
    quitar.dedup();
    let n = quitar.len();
    for j in quitar.into_iter().rev() {
        bloques.remove(j);
    }
    n
}

/// (v0.47, WB-4) ¿La línea anterior al ancla de una región entra en
/// ella? Regla general: una línea que comparte la banda de base del
/// ancla (a más de la tolerancia de agrupación, 2,5 pt —si no, serían
/// una sola línea— y a menos de 5 pt, el territorio del desplazado),
/// que empieza en otra columna conocida de la región, que ocupa una
/// columna que el ancla NO cubre con sus segmentos y que cabe dentro
/// del tramo horizontal del ancla es la misma fila visual del ancla
/// vista desde otra columna, no un renglón aparte: entra en la
/// región aunque el ancla no la cubra con sus segmentos. Sin esto,
/// el guarda WB-2 (que impide fusionar un renglón largo como
/// superíndice) dejaba fuera de la región la primera línea de una
/// columna lateral (Cosmos p96: «órbitas poco excéntricas situadas
/// a», a 2,7 pt del encabezado de dos columnas y en la columna
/// central) y la tabla de esa fila se perdía, aunque sus palabras
/// seguían en el documento como párrafos. El renglón anterior de la
/// MISMA columna que el ancla no entra: es cuerpo normal sobre la
/// tabla. Si el ancla ya tiene un segmento en la columna de la
/// previa, tampoco entra: es otro renglón de esa columna, que fluye
/// independiente y cuya base casi se alinea con la del ancla por azar
/// (Cosmos p119: el pie «oscurecida por densas nubes de polvo.» a
/// 4,6 pt de la fila de cuerpo «el proceso de formación estelar…»,
/// en la misma columna derecha que el ancla ya ocupa; sin este
/// guarda la región se volvía una tabla falsa). Y si la previa queda
/// fuera del tramo del ancla, tampoco entra: es de otro flujo (el
/// mismo pie de p119, a x 406,7, queda a la derecha del tramo del
/// ancla, que termina en ~380: es el pie centrado de una figura, no
/// una celda de la fila).
fn previa_en_region(
    previa: &Linea,
    ancla: &Linea,
    columnas: &[f32],
    hueco_segmento_min_pt: f32,
) -> bool {
    let dy = (ancla.y - previa.y).abs();
    if dy <= 2.5 || dy > 5.0 {
        return false;
    }
    if (previa.x - ancla.x).abs() <= 6.0 {
        return false;
    }
    // La previa llena un hueco de la fila del ancla: su columna no
    // puede ser una columna que el ancla ya ocupa con un segmento.
    if segmentos_de_linea(ancla, hueco_segmento_min_pt)
        .iter()
        .any(|(x, _)| (previa.x - *x).abs() <= 6.0)
    {
        return false;
    }
    // Y la previa cabe dentro del tramo horizontal del ancla: una
    // línea fuera de él es de otro flujo, no una celda de la fila.
    let x0_previa = previa
        .fragmentos
        .iter()
        .map(|f| f.x)
        .fold(f32::INFINITY, f32::min);
    let x1_previa = previa
        .fragmentos
        .iter()
        .map(|f| f.x + f.ancho)
        .fold(0.0f32, f32::max);
    let x0_ancla = ancla
        .fragmentos
        .iter()
        .map(|f| f.x)
        .fold(f32::INFINITY, f32::min);
    let x1_ancla = ancla
        .fragmentos
        .iter()
        .map(|f| f.x + f.ancho)
        .fold(0.0f32, f32::max);
    if x0_previa < x0_ancla - 6.0 || x1_previa > x1_ancla + 6.0 {
        return false;
    }
    previa
        .fragmentos
        .iter()
        .any(|f| columnas.iter().any(|c| (f.x - *c).abs() <= 6.0))
}

/// (v0.92, R143) Fila combinada sola dentro de la rejilla dibujada:
/// qué pasa — una fila de una sola celda combinada (texto centrado,
/// sin otra celda en la fila) no es línea ancla (un solo segmento)
/// y salía de la tabla como párrafo suelto antes de ella; por qué —
/// la región arranca en la primera línea ancla y la fila combinada
/// quedaba en el texto pendiente. Si la línea vive dentro de la
/// rejilla dibujada de la tabla que sigue —regla horizontal sobre
/// ella y otra entre ella y el ancla, ambas cubriendo el ancho de
/// la tabla, y las verticales exteriores cubriendo su banda y
/// llegando hasta el ancla— es una fila de la tabla, no un título:
/// entra en la región y el gridSpan se deriva de la ausencia de
/// verticales interiores en su banda (R143 en region_a_tabla). Un
/// título fuera de la rejilla no tiene regla sobre él ni verticales
/// que lo encierren, y sigue su camino de siempre.
fn fila_en_rejilla_dibujada(
    previa: &Linea,
    ancla: &Linea,
    reglas: &[crate::pdf_entrada::ReglaHorizontal],
    reglas_v: &[crate::pdf_entrada::ReglaVertical],
) -> bool {
    let dy = ancla.y - previa.y;
    if dy <= previa.tamano.max(6.0) || dy > 60.0 {
        return false;
    }
    let tramo = |l: &Linea| {
        (
            l.fragmentos.iter().map(|f| f.x).fold(f32::INFINITY, f32::min),
            l.fragmentos
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max),
        )
    };
    let (px0, px1) = tramo(previa);
    let (ax0, ax1) = tramo(ancla);
    let (tx0, tx1) = (px0.min(ax0), px1.max(ax1));
    // Regla sobre la previa y regla entre la previa y el ancla,
    // ambas cubriendo el tramo de la tabla.
    let cubre = |r: &crate::pdf_entrada::ReglaHorizontal| {
        r.x0 <= tx0 + 6.0 && r.x1 >= tx1 - 6.0
    };
    let arriba = reglas
        .iter()
        .filter(|r| cubre(r) && r.y < previa.y - 2.0 && r.y >= previa.y - 40.0)
        .map(|r| r.y)
        .fold(f32::NEG_INFINITY, f32::max);
    if !arriba.is_finite() {
        return false;
    }
    let entre = reglas
        .iter()
        .any(|r| cubre(r) && r.y > previa.y + 2.0 && r.y < ancla.y);
    if !entre {
        return false;
    }
    // Verticales exteriores en los extremos de esas reglas,
    // cubriendo la banda de la previa y llegando al ancla.
    let (gx0, gx1) = reglas
        .iter()
        .filter(|r| cubre(r) && (r.y - arriba).abs() <= 1.0)
        .map(|r| (r.x0, r.x1))
        .next()
        .unwrap_or((tx0, tx1));
    if px0 < gx0 - 3.0 || px1 > gx1 + 3.0 {
        return false;
    }
    let exterior = |x: f32| {
        reglas_v.iter().any(|r| {
            (r.x - x).abs() <= 6.0 && r.y0 <= previa.y && r.y1 >= ancla.y - 2.0
        })
    };
    exterior(gx0) && exterior(gx1)
}

/// Normaliza texto para comparar duplicados entre un cuadro flotante
/// y las celdas de tabla de la misma página (v0.48, W4-1): minúsculas
/// y solo alfanuméricos, sin espacios ni signos — el PDF dibuja
/// «CAMPOS FORMATIVOS» con espacio en el cuadro y «CAMPOSFORMATIVOS»
/// sin él en la celda de la segunda exportación de la boleta.
fn normalizar_texto_duplicado(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// ¿Duplica este cuadro de texto flotante el contenido de las celdas
/// de tabla de la misma página? (v0.48, W4-1) El PDF dibuja algunos
/// rótulos dos veces — una como texto del cuadro (la banda amarilla
/// «CAMPOS FORMATIVOS») y otra como celda de la tabla — y el cuadro
/// flotante tapa el título de la página siguiente. Cada corrida del
/// cuadro con 3+ letras debe ser subcadena del texto normalizado de
/// alguna celda, y su relleno (si lo lleva) debe ser el sombreado de
/// una de esas celdas: sin esa guarda, un cuadro con fondo propio
/// perdería su color al caer.
fn cuadro_duplica_celda(cuadro: &Bloque, bloques: &[(Bloque, f32)]) -> bool {
    let (parrafos, relleno) = match cuadro {
        Bloque::CuadroTexto {
            parrafos, relleno, ..
        } => (parrafos, relleno),
        _ => return false,
    };
    let mut corridas: Vec<String> = Vec::new();
    for p in parrafos {
        for c in &p.corridas {
            if c.texto.chars().filter(|ch| ch.is_alphabetic()).count() >= 3 {
                corridas.push(normalizar_texto_duplicado(&c.texto));
            }
        }
    }
    if corridas.is_empty() {
        return false;
    }
    // (texto normalizado, sombreado hex) de cada celda de la página.
    let mut celdas: Vec<(String, Option<String>)> = Vec::new();
    for (b, _) in bloques {
        if let Bloque::Tabla {
            encabezado,
            filas,
            titulo,
            ..
        } = b
        {
            let mut todas: Vec<&Celda> = Vec::new();
            if let Some(enc) = encabezado {
                todas.extend(enc.iter());
            }
            if let Some(tit) = titulo {
                todas.extend(tit.iter());
            }
            for fila in filas {
                todas.extend(fila.iter());
            }
            for celda in todas {
                let texto: String = celda
                    .lineas
                    .iter()
                    .flatten()
                    .map(|c| c.texto.as_str())
                    .collect();
                celdas.push((normalizar_texto_duplicado(&texto), celda.sombreado.clone()));
            }
        }
    }
    if celdas.is_empty() {
        return false;
    }
    // Cada corrida debe vivir en alguna celda.
    if !corridas.iter().all(|corrida| {
        !corrida.is_empty()
            && celdas
                .iter()
                .any(|(texto, _)| texto.contains(corrida.as_str()))
    }) {
        return false;
    }
    // Con relleno, alguna celda que cubre una corrida debe llevar ese
    // mismo sombreado: el color sobrevive en la celda.
    match relleno {
        None => true,
        Some((r, g, b)) => {
            let hex = format!("{r:02X}{g:02X}{b:02X}");
            celdas.iter().any(|(texto, sombreado)| {
                sombreado.as_deref() == Some(hex.as_str())
                    && corridas
                        .iter()
                        .any(|corrida| texto.contains(corrida.as_str()))
            })
        }
    }
}

/// (v0.78, R89) ¿La línea `j` continúa la rejilla de la región?
/// Qué pasa: una tabla con relleno de celda generoso (tablas HTML o
/// de Word con padding vertical) separa sus filas 31-33 pt con
/// fuente de 10,5 pt, y el límite absoluto de hueco de la región
/// (30 pt) cortaba la región fila a fila: cada fila quedaba suelta
/// y la tabla se degradaba a líneas centradas. Por qué la guarda es
/// general: lo que identifica una fila más de la misma tabla no es
/// el hueco, es que sus segmentos caen en las mismas columnas que
/// la fila ancla anterior (inicios o bordes derechos coincidentes
/// en al menos la mitad de los segmentos, mínimo dos) con el mismo
/// tamaño de fuente. El hueco se acota a 4× el tamaño (una fila con
/// padding no se separa más; un bloque nuevo tras un hueco mayor
/// sigue cortando) y el corte por «borde superior de marco» tampoco
/// se aplica: en tablas con borde por celda (Chromium pinta el
/// borde de cada celda) los lados verticales empiezan en cada
/// separador de fila, y eso no es una tabla nueva si la fila de
/// abajo continúa las columnas de la de arriba. (v0.78, guarda) La
/// alineación sola no basta: en un diagrama los nombres de cada
/// nivel también caen en columnas alineadas y la región tragaba
/// niveles enteros como tabla. Se exige además evidencia de rejilla
/// pintada: una banda de relleno de celda (alto entre 1,2× y 5×
/// el tamaño) que cubra la fila anterior o la nueva en al menos el
/// 40% de su vano. Las tablas con padding y relleno/borde por celda
/// la tienen (cabecera o filas alternas); un diagrama de cápsulas
/// dibujadas, no.
fn fila_continua_rejilla(
    lineas: &[Linea],
    es_ancla: &[bool],
    i: usize,
    j: usize,
    rellenos: &[crate::pdf_entrada::Relleno],
    config: &Config,
) -> bool {
    if !es_ancla[j] {
        return false;
    }
    let hueco = lineas[j].y - lineas[j - 1].y;
    if hueco > 4.0 * lineas[j].tamano.max(6.0) {
        return false;
    }
    let segs_j = segmentos_de_linea(&lineas[j], config.hueco_segmento_min_pt);
    if segs_j.len() < 2 {
        return false;
    }
    let borde = |frags: &[crate::pdf_entrada::Fragmento]| {
        frags.iter().map(|f| f.x + f.ancho).fold(0.0f32, f32::max)
    };
    let Some(prev) = (i..j).rev().find(|k| es_ancla[*k]) else {
        return false;
    };
    if (lineas[j].tamano - lineas[prev].tamano).abs() > 1.5 {
        return false;
    }
    let segs_p = segmentos_de_linea(&lineas[prev], config.hueco_segmento_min_pt);
    if segs_p.len() < 2 {
        return false;
    }
    let coinciden = segs_j
        .iter()
        .filter(|(x, frags)| {
            segs_p.iter().any(|(xp, frags_p)| {
                (*x - *xp).abs() <= 6.0 || (borde(frags) - borde(frags_p)).abs() <= 6.0
            })
        })
        .count();
    if coinciden < 2 || coinciden * 2 < segs_j.len().min(segs_p.len()) {
        return false;
    }
    // Evidencia de rejilla pintada (ver guarda en el doc).
    let tam = lineas[j].tamano.max(6.0);
    [prev, j].iter().any(|&k| {
        let (x0, x1) = (
            lineas[k].fragmentos.iter().map(|f| f.x).fold(f32::INFINITY, f32::min),
            lineas[k]
                .fragmentos
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max),
        );
        let vano = (x1 - x0).max(1.0);
        // El relleno va por celda: se suma el solape de todas las
        // bandas que cubren la base (una sola celda no llega al 40%
        // del vano de la fila). (v0.79, R97) Solo cuentan bandas
        // que teselan como celdas: otra banda con la misma y0/y1
        // (±1 pt) y borde x compartido (±1,5 pt). Qué pasa: una
        // caja de párrafo enmarcada (captura de pantalla con dos
        // columnas de prosa) tiene alto de «celda» para fuente
        // pequeña y su relleno salvaba el hueco de párrafo entre
        // dos cajas, fusionándolas en una tabla. Por qué la guarda
        // es general: las celdas de una fila teselan entre sí; una
        // caja de párrafo no tesela con nada.
        let candidatas: Vec<&crate::pdf_entrada::Relleno> = rellenos
            .iter()
            .filter(|r| {
                let alto = r.y1 - r.y0;
                alto >= 1.2 * tam
                    && alto <= 5.0 * tam
                    && r.y0 < lineas[k].y
                    && lineas[k].y < r.y1 + 2.0
            })
            .collect();
        let cubierto: f32 = candidatas
            .iter()
            .filter(|r| {
                candidatas.iter().any(|o| {
                    (o.x0 - r.x0).abs() > 1.5
                        && (o.y0 - r.y0).abs() <= 1.0
                        && (o.y1 - r.y1).abs() <= 1.0
                        && ((o.x1 - r.x0).abs() <= 1.5 || (o.x0 - r.x1).abs() <= 1.5)
                })
            })
            .map(|r| (r.x1.min(x1) - r.x0.max(x0)).max(0.0))
            .sum();
        cubierto >= 0.4 * vano
    })
}

/// (v0.78, R94) ¿La región es flujo de texto a dos columnas?
/// Qué pasa: en una página a dos columnas los renglones de ambas
/// columnas se entrelazan por y, y el hueco de párrafo de una
/// columna (paso + espacio) supera el corte de «línea de un solo
/// segmento tras hueco» pensado para tablas: la región se partía
/// en cada párrafo y el resto salía a todo lo ancho, ganando
/// páginas. Por qué la guarda es general: el flujo a dos columnas
/// se reconoce porque los inicios de línea se agrupan en dos x
/// fijas (el margen de cada columna, desfasadas media línea entre
/// sí) con renglones de ancho de columna; una tabla empieza sus
/// filas en un solo borde izquierdo y no cumple la guarda.
fn es_flujo_dos_columnas(
    lineas: &[Linea],
    es_ancla: &[bool],
    i: usize,
    j: usize,
    ancho_pagina: f32,
    _config: &Config,
) -> bool {
    // Las columnas de texto van desfasadas media línea entre sí:
    // cada renglón es de una sola columna y los inicios de línea se
    // agrupan en dos x fijas (el margen de cada columna), con
    // renglones de ancho de columna (<= 45% de la página). Una
    // tabla, en cambio, empieza sus filas en un solo borde
    // izquierdo; una fila de tarjetas tiene pocos renglones.
    if j - i < 8 {
        return false;
    }
    let inicios: Vec<f32> = (i..j)
        .map(|k| {
            lineas[k]
                .fragmentos
                .iter()
                .map(|f| f.x)
                .fold(f32::INFINITY, f32::min)
        })
        .collect();
    let racimos_x = racimos(inicios.clone(), 6.0);
    if racimos_x.len() != 2 {
        return false;
    }
    let mut conteo = [0usize; 2];
    let mut anchos_ok = 0usize;
    for (n, k) in (i..j).enumerate() {
        let x0 = inicios[n];
        let x1 = lineas[k]
            .fragmentos
            .iter()
            .map(|f| f.x + f.ancho)
            .fold(0.0f32, f32::max);
        if x1 - x0 <= 0.45 * ancho_pagina {
            anchos_ok += 1;
        }
        for (c, centro) in racimos_x.iter().enumerate() {
            if (x0 - *centro).abs() <= 6.0 {
                conteo[c] += 1;
            }
        }
    }
    // (v0.79, R97) Flujo = renglones de UNA columna alternados.
    // Qué pasa: una rejilla enmarcada de captura (dos columnas de
    // prosa en la misma base) también agrupa inicios en dos x y
    // suprimía el corte entre dos cajas, fusionándolas. Si más de
    // un tercio de los renglones ya traen ambas columnas en la
    // misma base (anclas), es rejilla, no flujo.
    let anclas = (i..j).filter(|k| es_ancla[*k]).count();
    if anclas * 3 > j - i {
        return false;
    }
    conteo[0] >= 3
        && conteo[1] >= 3
        && (conteo[0] + conteo[1]) * 10 >= (j - i) * 8
        && anchos_ok * 10 >= (j - i) * 8
        && racimos_x[1] - racimos_x[0] >= 0.25 * ancho_pagina
}

/// (v0.97, R152) Orden geométrico de las líneas de la página y tamaño
/// modal del cuerpo. Extraído verbatim de `reconstruir_pagina`.
fn lineas_ordenadas_pagina<'a>(
    lineas: &'a [Linea],
    sin_tablas: bool,
    config: &Config,
) -> (std::borrow::Cow<'a, [Linea]>, f32) {
// Orden de líneas para la maquinaria geométrica (v0.14): las líneas
// llegan en orden de estructura (lectura lógica), pero la detección
// de tablas es geométrica y necesita las líneas ordenadas por y.
// Una fila de tabla tiene sus celdas a distintas alturas (la celda
// de la hora va centrada en vertical) y con el orden del árbol la y
// sube y baja entre líneas seguidas: el escaneo de regiones se
// rompía y el simposio pasaba de 4 tablas a 11. Si el grupo trae
// líneas de tabla (2+ segmentos, sin marcador de lista) y la y no
// es monótona, se ordena por y; si no hay tablas, o la y ya es
// monótona, se respeta el orden de estructura. En diapositivas no
// hay regiones (sin_tablas) y no se reordena nunca.
let lineas: std::borrow::Cow<[Linea]> = if !sin_tablas {
    let hay_tabla = lineas.iter().any(|l| {
        segmentos_de_linea(l, config.hueco_segmento_min_pt).len() >= 2 && marcador_de_linea(l, config).is_none()
    });
    let y_monotona = lineas
        .windows(2)
        .all(|w| w[0].y <= w[1].y + 2.5);
    if hay_tabla && !y_monotona {
        let mut v = lineas.to_vec();
        v.sort_by(|a, b| {
            a.y.partial_cmp(&b.y)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
        });
        std::borrow::Cow::Owned(v)
    } else {
        std::borrow::Cow::Borrowed(lineas)
    }
} else {
    std::borrow::Cow::Borrowed(lineas)
};
// (v0.39) Tamaño del cuerpo de esta página (modal): el umbral de
// título es relativo a él (ver tamano_cuerpo_pagina). Se pasa a
// lineas_a_parrafos para que un cuerpo de diapositiva (20–32 pt)
// no salga como Heading 1.
let tam_cuerpo = tamano_cuerpo_pagina(&lineas, true);
    (lineas, tam_cuerpo)
}

/// (v0.97, R152) Filtro de tarjetas (degradados y rectángulos sólidos
/// con texto encima en diapositivas) y sus cajas. Extraído verbatim de
/// `reconstruir_pagina`.
#[allow(clippy::too_many_arguments)]
fn filtrar_tarjetas_pagina<'a>(
    lineas: &[Linea],
    rellenos: &'a [crate::pdf_entrada::Relleno],
    degradados: &'a [crate::pdf_entrada::Degradado],
    bordes_imagen: &[(f32, f32, f32, f32)],
    ancho_pagina: f32,
    alto_pagina: f32,
    sin_tablas: bool,
) -> (
    std::borrow::Cow<'a, [crate::pdf_entrada::Degradado]>,
    std::borrow::Cow<'a, [crate::pdf_entrada::Relleno]>,
    Vec<(f32, f32, f32, f32)>,
) {
// (v0.43, punto 6b) Tarjetas de degradado: en diapositivas
// (`sin_tablas`), un degradado con texto encima es una tarjeta
// y sale como forma anclada detrás del texto (ver
// `formas_tarjeta`); no se pasa como sombreado de
// párrafo, porque el sombreado pintaría una banda de ancho
// completo con el color dominante aproximado en vez de la caja
// medida (la portada del Cosmos: C9CCCE a todo lo ancho en vez
// de la caja de ~150 pt del título). En páginas normales la
// forma no se puede anclar y el degradado sigue como sombreado.
// (v0.46, WF) Igual para los rectángulos sólidos (ver
// `es_tarjeta_relleno`): la caja gris de la portada es un `re`
// sólido, no un degradado. Las cajas de las tarjetas se guardan
// para el post-pase de texto claro (un texto claro sobre una
// tarjeta conserva su color: la tarjeta es su fondo).
let mut cajas_tarjeta: Vec<(f32, f32, f32, f32)> = Vec::new();
// (v0.47, WF) Centros e imágenes comunes de las tarjetas: los
// dos filtros (degradados y rellenos) usan los mismos.
let centros_tarjeta: Vec<(f32, f32)> = lineas
    .iter()
    .flat_map(|l| l.fragmentos.iter())
    .map(|f| (f.x + f.ancho / 2.0, f.y - f.tamano / 2.0))
    .collect();
let imagenes_tarjeta: Vec<(f32, f32, f32, f32)> = bordes_imagen
    .iter()
    .map(|(x0, x1, y0, y1)| (*x0, *y0, *x1, *y1))
    .collect();
let degradados: std::borrow::Cow<[crate::pdf_entrada::Degradado]> = if sin_tablas {
    for d in degradados.iter() {
        if es_tarjeta_degradado(
            d,
            &centros_tarjeta,
            rellenos,
            &imagenes_tarjeta,
            ancho_pagina,
            alto_pagina,
        ) {
            cajas_tarjeta.push((d.x0, d.y0, d.x1, d.y1));
        }
    }
    std::borrow::Cow::Owned(
        degradados
        .iter()
        .filter(|d| {
            !es_tarjeta_degradado(
                d,
                &centros_tarjeta,
                rellenos,
                &imagenes_tarjeta,
                ancho_pagina,
                alto_pagina,
            )
        })
        .cloned()
        .collect(),
    )
} else {
    std::borrow::Cow::Borrowed(degradados)
};
// (v0.46, WF) Tarjetas de rectángulo sólido: mismo filtro que
// para los degradados, con los mismos centros e imágenes.
let rellenos: std::borrow::Cow<[crate::pdf_entrada::Relleno]> = if sin_tablas {
    for r in rellenos.iter() {
        if es_tarjeta_relleno(r, &centros_tarjeta, &imagenes_tarjeta, ancho_pagina, alto_pagina) {
            cajas_tarjeta.push(crate::reconstruccion_tablas::rect_pintado_relleno(
                r,
            ));
        }
    }
    std::borrow::Cow::Owned(
        rellenos
        .iter()
        .filter(|r| {
            !es_tarjeta_relleno(r, &centros_tarjeta, &imagenes_tarjeta, ancho_pagina, alto_pagina)
        })
        .cloned()
        .collect(),
    )
} else {
    std::borrow::Cow::Borrowed(rellenos)
};
    (degradados, rellenos, cajas_tarjeta)
}

/// (v0.97, R152) Columnas globales de la página, líneas ancla y factor
/// de paso de renglón medido. Extraído verbatim de
/// `reconstruir_pagina`.
fn columnas_y_paso_pagina(
    lineas: &[Linea],
    config: &Config,
) -> (Vec<f32>, Vec<bool>, f32) {
// Columnas globales: inicios de segmento de las líneas "ancla"
// (líneas con 2+ segmentos separados por huecos grandes).
let mut inicios_columna: Vec<f32> = Vec::new();
let mut es_ancla: Vec<bool> = Vec::new();
for linea in lineas {
    let segs = segmentos_de_linea(linea, config.hueco_segmento_min_pt);
    // Una línea de lista ("• Punto", "1. Paso") tiene 2 segmentos pero
    // no es una fila de tabla.
    let ancla = segs.len() >= 2 && marcador_de_linea(linea, config).is_none();
    es_ancla.push(ancla);
    if ancla {
        for (x, _) in &segs {
            inicios_columna.push(*x);
        }
    }
}
let columnas = racimos(inicios_columna, 5.0);
// (v0.47, WD, temporal) Volcado del bucle de regiones con
// NWISH_DEBUG_REGION=1: columnas de la página y líneas (y,
// nº de segmentos, ancla, x0, texto) para diagnosticar por qué
// una región se parte en una página y no en otra.
if std::env::var_os("NWISH_DEBUG_REGION").is_some() {
    eprintln!(
        "[region] columnas: {:?}",
        columnas
            .iter()
            .map(|c| (c * 10.0).round() / 10.0)
            .collect::<Vec<_>>()
    );
    for (k, linea) in lineas.iter().enumerate() {
        let segs = segmentos_de_linea(linea, config.hueco_segmento_min_pt);
        let texto: String = linea
            .fragmentos
            .iter()
            .map(|f| f.texto.as_str())
            .collect::<Vec<_>>()
            .join("");
        eprintln!(
            "[region] L{:2} y={:7.1} tam={:4.1} nseg={} ancla={} x0={:6.1} fx=[{:.1},{:.1}] {:?}",
            k,
            linea.y,
            linea.tamano,
            segs.len(),
            es_ancla[k] as u8,
            linea.x,
            linea
                .fragmentos
                .iter()
                .map(|f| f.x)
                .fold(f32::INFINITY, f32::min),
            linea
                .fragmentos
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max),
            texto.chars().take(60).collect::<String>()
        );
    }
}

// Paso de renglón medido: el menor hueco entre dos baselines
// seguidas del cuerpo con el mismo tamaño es el paso (los demás
// huecos llevan además el después del párrafo). Sirve para medir
// el después exacto (ver despues_de). Se mide solo con líneas del
// tamaño modal del cuerpo: el paso de un título (más grande) no
// es el del cuerpo y falsearía todos los después. Los títulos
// quedan fuera tomando solo tamaños hasta la mediana de la página
// (un título de dos líneas no puede dominar el modal).
let mut factor_paso = 1.2f32;
{
    // Tamaño modal de las líneas de cuerpo (no anclas), entre los
    // tamaños hasta la mediana (sin títulos).
    let mut tamanos: Vec<f32> = lineas
        .iter()
        .enumerate()
        .filter(|(k, _)| !es_ancla[*k])
        .map(|(_, l)| l.tamano)
        .collect();
    tamanos.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mediana_tam = if tamanos.is_empty() {
        0.0
    } else {
        tamanos[tamanos.len() / 2]
    };
    let mut conteo: Vec<(i32, usize)> = Vec::new();
    for (k, linea) in lineas.iter().enumerate() {
        if es_ancla[k] || linea.tamano > mediana_tam {
            continue;
        }
        let t = linea.tamano.round() as i32;
        if let Some(e) = conteo.iter_mut().find(|(v, _)| *v == t) {
            e.1 += 1;
        } else {
            conteo.push((t, 1));
        }
    }
    let modal = conteo
        .iter()
        .max_by_key(|(_, n)| *n)
        .map(|(t, _)| *t as f32)
        .unwrap_or(0.0);
    let mut min_razon = f32::INFINITY;
    for k in 0..lineas.len().saturating_sub(1) {
        if es_ancla[k] || es_ancla[k + 1] {
            continue;
        }
        let (x, y) = (&lineas[k], &lineas[k + 1]);
        if modal > 0.0
            && ((x.tamano - modal).abs() > 0.5 || (y.tamano - modal).abs() > 0.5)
        {
            continue;
        }
        if (x.tamano - y.tamano).abs() > 0.5 || x.tamano < 6.0 {
            continue;
        }
        let hueco = y.y - x.y;
        if hueco <= 0.0 {
            continue;
        }
        let razon = hueco / x.tamano;
        if (1.0..=3.0).contains(&razon) {
            min_razon = min_razon.min(razon);
        }
    }
    if min_razon.is_finite() {
        factor_paso = min_razon;
    }
}
    (columnas, es_ancla, factor_paso)
}

/// (v0.97, R152) Contexto inmutable de una página en reconstrucción:
/// entradas de la página y medidas previas al bucle de regiones.
struct ContextoPagina<'a> {
    lineas: &'a [Linea],
    ancho_pagina: f32,
    alto_pagina: f32,
    reglas: &'a [crate::pdf_entrada::ReglaHorizontal],
    reglas_v: &'a [crate::pdf_entrada::ReglaVertical],
    rellenos: &'a [crate::pdf_entrada::Relleno],
    degradados: &'a [crate::pdf_entrada::Degradado],
    bordes_imagen: &'a [(f32, f32, f32, f32)],
    margenes: (f32, f32, f32, f32),
    sin_tablas: bool,
    config: &'a Config,
    cajas_fondo: &'a [(f32, f32, f32, f32)],
    bandas_pagina: &'a [(f32, f32)],
    tam_cuerpo: f32,
    factor_paso: f32,
    columnas: Vec<f32>,
    es_ancla: Vec<bool>,
}

/// (v0.97, R152) Estado mutable del bucle de regiones de una página:
/// bloques emitidos, texto pendiente, última base (y, tamaño,
/// es_tabla) para medir el antes tras una tabla, reporte y las
/// muestras/estado que se comparten con el resto del documento.
struct EstadoPagina<'a> {
    bloques: Vec<(Bloque, f32)>,
    texto_pendiente: Vec<Linea>,
    prev_fin: Option<(f32, f32, bool)>,
    reporte: ReporteReconstruccion,
    listas: &'a mut EstadoListas,
    muestras_interlineado: &'a mut Vec<(f32, f32)>,
    muestras_paso: &'a mut Vec<(f32, f32)>,
    muestras_despues: &'a mut Vec<(f32, f32)>,
    muestras_despues_lista: &'a mut Vec<(f32, f32)>,
    primera_info: &'a mut Option<(f32, f32)>,
}

/// (v0.97, R152) Antes del primer párrafo de un lote que sigue a una
/// tabla. Solo para párrafos normales: un título lleva su "antes" del
/// estilo (Heading1/2) y medirlo del hueco lo duplicaría (el hueco
/// incluye además el pie de la tabla y la altura del renglón). Antes
/// clausura dentro de `reconstruir_pagina`; cuerpo verbatim.
fn antes_tras_tabla_pagina(
    tam_cuerpo: f32,
    prev_fin: Option<(f32, f32, bool)>,
    primera: &Linea,
) -> f32 {
    // (v0.39) Título por tamaño relativo al cuerpo de la página,
    // no por el 13 pt absoluto de antes (un cuerpo de diapositiva
    // a 32 pt no es un título).
    if nivel_titulo_por_tamano(primera.tamano, tam_cuerpo).is_some() {
        return 0.0;
    }
    match prev_fin {
        Some((y_prev, tam_prev, true)) => {
            antes_tras_tabla(primera.y - y_prev, tam_prev, primera.tamano)
        }
        _ => 0.0,
    }
}

/// (v0.97, R152) Región de tabla/columnas que abre en la línea ancla
/// `i`: cierra el texto pendiente, extiende la región y procesa sus
/// subregiones. Extraído verbatim de `reconstruir_pagina`; devuelve el
/// índice siguiente a la región.
/// (v0.97, R152) Aparta la candidata a título, la línea previa y la
/// racha de columnas previa al ancla, y vacía el texto pendiente como
/// párrafos. Extraído verbatim de `procesar_region_pagina`.
fn apartar_previas_region(
    ctx: &ContextoPagina,
    estado: &mut EstadoPagina,
    i: usize,
) -> (Option<Linea>, Option<Linea>, Vec<Linea>) {
// Cierra el texto pendiente y abre una región de tabla.
// La última línea del texto pendiente puede ser la fila de
// título de la tabla (un solo segmento, sin enlace, que
// empieza en el borde izquierdo de la tabla): se aparta
// como candidata y se decide dentro de region_a_tabla; si
// no se acepta, sale como párrafo normal antes de la tabla.
let mut titulo_candidato: Option<Linea> = None;
// (v0.47, WB-4) La línea anterior al ancla puede ser su
// misma fila vista desde otra columna: se aparta igual que
// la candidata a título y se antepone a la región en vez
// de salir como párrafo. Es excluyente con la candidata a
// título (esta exige la misma x que el ancla; la previa
// exige otra columna).
let mut previa: Option<Linea> = None;
// (v0.85, R126) Racha de columnas previa al ancla.
let mut previas_banda: Vec<Linea> = Vec::new();
if !estado.texto_pendiente.is_empty() {
    let ultimo = estado.texto_pendiente.last().unwrap();
    // (v0.59, R6) La última línea no se aparta como
    // candidata a título si continúa el párrafo de la
    // anterior (mismo tamaño, paso normal, misma x):
    // pertenece a su párrafo, no a la tabla. Tampoco si
    // no puede ser título (su tamaño no llega a 1,3× el
    // de la primera fila: el mismo criterio que
    // `region_a_tabla` usa para aceptarla).
    let continua_parrafo = estado.texto_pendiente.len() >= 2 && {
        let prev = &estado.texto_pendiente[estado.texto_pendiente.len() - 2];
        (ultimo.tamano - prev.tamano).abs() <= 2.0
            && ultimo.y - prev.y <= 1.6 * prev.tamano.max(8.0)
            && (ultimo.x - prev.x).abs() <= 10.0
    };
    let es_candidato = !continua_parrafo
        && ultimo.tamano >= 1.3 * ctx.lineas[i].tamano
        && segmentos_de_linea(ultimo, ctx.config.hueco_segmento_min_pt).len() == 1
        && ultimo.fragmentos.iter().all(|f| f.enlace.is_none())
        && (ultimo.x - ctx.lineas[i].x).abs() <= 6.0;
    // (v0.85, R126) Qué pasa: en una página a dos
    // columnas la región arranca en la primera línea
    // ancla (ambas columnas en la misma base), pero el
    // flujo de columnas ya empezó antes: las primeras
    // líneas de cada columna van desfasadas y no son
    // ancla, así que quedaban como texto pendiente y
    // salían como párrafos sueltos ordenados por y
    // (columna derecha antes que el título de la
    // izquierda: artículo, «relativa y β…» y «térmico
    // η…» antes de «1. Introducción»). Por qué la
    // guarda es general: la racha final del texto
    // pendiente contenida cada línea en UNA banda de
    // columna de la página, con líneas en AMBAS bandas
    // y huecos cortos entre bases, es flujo de dos
    // columnas ya empezado, no un título ni un pie
    // (esos cruzan las bandas o viven en una sola).
    // La racha encabeza la región y la clasificación
    // de la región (columnas/tabla) decide su destino
    // como el resto de líneas.
    if ctx.bandas_pagina.len() >= 2 {
        let banda_de = |l: &Linea| -> Option<usize> {
            let x0 = l.fragmentos.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
            let x1 = l.fragmentos.iter().map(|f| f.x + f.ancho).fold(0.0f32, f32::max);
            ctx.bandas_pagina.iter().position(|(b0, b1)| x0 >= b0 - 6.0 && x1 <= b1 + 6.0)
        };
        let mut ini = estado.texto_pendiente.len();
        while ini > 0 {
            let l = &estado.texto_pendiente[ini - 1];
            if banda_de(l).is_none() {
                break;
            }
            if ini < estado.texto_pendiente.len() {
                let sig = &estado.texto_pendiente[ini];
                if sig.y - l.y > 2.2 * l.tamano.max(8.0) {
                    break;
                }
            }
            ini -= 1;
        }
        let racha = &estado.texto_pendiente[ini..];
        let bandas_tocadas: Vec<usize> =
            racha.iter().filter_map(|l| banda_de(l)).collect();
        let ambas = bandas_tocadas.iter().any(|b| *b == 0)
            && bandas_tocadas.iter().any(|b| *b >= 1);
        let hueco_ancla = ctx.lineas[i].y
            - racha.last().map(|l| l.y).unwrap_or(ctx.lineas[i].y);
        // Guarda de tamaño homogéneo: una racha con
        // rótulos de figura (5,8 pt) junto a un título
        // (12 pt) no es flujo de columnas, es la
        // leyenda de una figura que rodea al texto
        // (pesado p.1: «Financial Reports»/«Textbooks»
        // junto a «Abstract»); el flujo real mezcla
        // cuerpo y título de sección (10,5/12 = 0,88).
        let tam_min = racha.iter().map(|l| l.tamano).fold(f32::INFINITY, f32::min);
        let tam_max = racha.iter().map(|l| l.tamano).fold(0.0f32, f32::max);
        if racha.len() >= 2
            && ambas
            && tam_min >= 0.75 * tam_max
            && hueco_ancla <= 3.0 * ctx.lineas[i].tamano.max(8.0)
        {
            if std::env::var_os("NWISH_DEBUG_REGION").is_some() {
                eprintln!(
                    "[region] previas_banda n={} tams={:?} {:?}",
                    racha.len(),
                    racha.iter().map(|l| l.tamano).collect::<Vec<_>>(),
                    racha
                        .iter()
                        .map(|l| l
                            .fragmentos
                            .iter()
                            .map(|f| f.texto.as_str())
                            .collect::<Vec<_>>()
                            .join(""))
                        .collect::<Vec<_>>()
                );
            }
            previas_banda = racha.to_vec();
        }
    }
    let n_vaciar = if !previas_banda.is_empty() {
        estado.texto_pendiente.len() - previas_banda.len()
    } else if es_candidato {
        titulo_candidato = Some(ultimo.clone());
        estado.texto_pendiente.len() - 1
    } else if !continua_parrafo
        && (previa_en_region(
            ultimo,
            &ctx.lineas[i],
            &ctx.columnas,
            ctx.config.hueco_segmento_min_pt,
        ) || fila_en_rejilla_dibujada(ultimo, &ctx.lineas[i], ctx.reglas, ctx.reglas_v))
    {
        previa = Some(ultimo.clone());
        estado.texto_pendiente.len() - 1
    } else {
        estado.texto_pendiente.len()
    };
    if n_vaciar > 0 {
        let antes = antes_tras_tabla_pagina(ctx.tam_cuerpo, estado.prev_fin, &estado.texto_pendiente[0]);
        estado.bloques.extend(lineas_a_parrafos(
            &estado.texto_pendiente[..n_vaciar],
            estado.listas,
            estado.muestras_paso,
            estado.muestras_despues,
            estado.muestras_despues_lista,
            estado.primera_info,
            Some((ctx.lineas[i].y, ctx.lineas[i].tamano, true)),
            ctx.ancho_pagina / 2.0,
            ctx.factor_paso,
            antes,
            ctx.degradados,
            ctx.rellenos,
            ctx.bordes_imagen,
            ctx.margenes,
            ctx.config,
            ctx.tam_cuerpo,
        ));
        if let Some(ult) = estado.texto_pendiente[..n_vaciar].last() {
            estado.prev_fin = Some((ult.y, ult.tamano, false));
        }
    }
    estado.texto_pendiente.clear();
}
    (titulo_candidato, previa, previas_banda)
}

/// (v0.97, R152) Extiende la región desde el ancla `i` mientras las
/// líneas pertenezcan a ella (columna conocida, vano de las anclas o
/// columna de imagen) y ningún corte la cierre. Extraído verbatim de
/// `procesar_region_pagina`; devuelve el índice siguiente a la región.
/// (v0.97, R152) Columnas definidas por imágenes lado a lado sobre
/// el ancla. Extraído verbatim de `extender_region_pagina`.
fn columnas_imagen_region(ctx: &ContextoPagina, i: usize) -> Vec<(f32, f32)> {
// (v0.51, W3) Columnas de imagen: dos o más imágenes lado
// a lado en la misma banda definen las columnas de una
// tabla sin bordes, y el texto bajo cada imagen (su pie y
// su párrafo) pertenece a la columna de esa imagen aunque
// sus renglones no empiecen en una columna conocida de la
// página: el pie va centrado bajo su foto y el párrafo
// empieza en el borde de la foto, no en el inicio del
// pie, así que ni la columna ni el vano los admiten.
// Solo valen imágenes que quedan justo encima de la línea
// ancla (su borde inferior a 40 pt como mucho por encima
// de ella), que solapan en x con un segmento del ancla y
// que no se solapan entre sí en x (lado a lado, no una
// encima de otra ni una sola imagen ancha): sin esas
// guardas, una imagen de fondo o una figura suelta
// admitiría el cuerpo que sigue. (bordes_imagen ya trae
// solo imágenes de menos del 90% del ancho de página.)
let columnas_imagen: Vec<(f32, f32)> = {
    let segs_ancla =
        segmentos_de_linea(&ctx.lineas[i], ctx.config.hueco_segmento_min_pt);
    let mut cols: Vec<(f32, f32)> = Vec::new();
    for &(ix0, ix1, _iy0, iy1) in ctx.bordes_imagen {
        if iy1 > ctx.lineas[i].y || ctx.lineas[i].y - iy1 > 40.0 {
            continue;
        }
        let solapa_ancla = segs_ancla.iter().any(|(sx, frags)| {
            let sfin = frags
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max);
            ix0 <= sfin && ix1 >= *sx
        });
        if solapa_ancla {
            cols.push((ix0, ix1));
        }
    }
    cols.sort_by(|a, b| {
        a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    cols.dedup();
    // Lado a lado: al menos dos imágenes sin solape en x.
    let lado_a_lado =
        cols.len() >= 2 && cols.windows(2).all(|w| w[1].0 >= w[0].1 - 6.0);
    if lado_a_lado {
        cols
    } else {
        Vec::new()
    }
};
    columnas_imagen
}

/// (v0.97, R152) ¿La línea `j` pertenece a la región que abre en
/// `i`? (columna conocida, vano de las anclas o columna de imagen).
/// Extraído verbatim de `extender_region_pagina`.
fn linea_en_columna_region(
    ctx: &ContextoPagina,
    i: usize,
    j: usize,
    columnas_imagen: &[(f32, f32)],
) -> bool {
// La línea pertenece a la región si algún fragmento cae
// en una columna conocida (no solo el inicio de línea).
// (v0.47, WD) O si empieza dentro del vano horizontal
// de las líneas ancla de la región: en la boleta, las
// filas de observaciones y de calificaciones son de un
// solo segmento y su columna no existe en las columnas
// de página (en unas páginas el marcador de periodo
// comparte base con el campo y crea la columna, en
// otras no), pero caen dentro del vano de la tabla.
// El vano se mide solo con las anclas para que las
// líneas sueltas no lo ensanchen poco a poco. Y el
// borde izquierdo medido de la línea (su x) también
// vale: el x de un fragmento puede quedar desfasado
// tras reubicarlo de línea (el motor reubica
// superíndices sin actualizar el x de la línea de
// origen), y el x medido de la línea es la posición
// visual que manda.
let en_columna = ctx.lineas[j].fragmentos.iter().any(|f| {
    ctx.columnas.iter().any(|c| (f.x - *c).abs() <= 6.0)
}) || ctx.columnas
    .iter()
    .any(|c| (ctx.lineas[j].x - *c).abs() <= 6.0)
    || {
        // (v0.47, WD) Vano de anclas, SOLO para
        // renglones de un solo segmento y estrechos:
        // el marcador de una fila de tabla («3er»,
        // «CIENTÍFICO», el nombre envuelto de un
        // campo) cae dentro del vano de la tabla
        // aunque su columna no exista en las columnas
        // de página. Sin el límite de segmento y
        // ancho, el vano tragaba renglones de texto
        // corrido (anchos, de varios segmentos) dentro
        // de la región de una figura y la región
        // crecía hasta dejar de parecer texto en
        // columnas ni tabla (Cosmos: 10 tablas
        // perdidas; el vano sin límite admitía el
        // cuerpo bajo las figuras).
        let segs = segmentos_de_linea(
            &ctx.lineas[j],
            ctx.config.hueco_segmento_min_pt,
        );
        if segs.len() != 1 {
            false
        } else {
            let (x_ini, frags) = &segs[0];
            let ancho = frags
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max)
                - *x_ini;
            if ancho > 80.0 {
                false
            } else {
                let (mut smin, mut smax) =
                    (f32::INFINITY, 0.0f32);
                for k in i..j {
                    if ctx.es_ancla[k] {
                        for f in &ctx.lineas[k].fragmentos {
                            smin = smin.min(f.x);
                            smax = smax.max(f.x + f.ancho);
                        }
                    }
                }
                smin.is_finite()
                    && (ctx.lineas[j].fragmentos.iter().any(|f| {
                        f.x >= smin - 6.0 && f.x <= smax + 6.0
                    }) || (ctx.lineas[j].x >= smin - 6.0
                        && ctx.lineas[j].x <= smax + 6.0))
            }
        }
    }
    || {
        // (v0.51, W3) Columna de imagen (ver
        // columnas_imagen): el renglón vive bajo una
        // de las fotos de la tabla si su intervalo
        // horizontal cabe dentro del de la foto (12 pt
        // de holgura: el texto empieza en el margen
        // de la celda y la foto va centrada en ella).
        // Un renglón a todo lo ancho no cabe en
        // ninguna foto y no entra por aquí.
        if columnas_imagen.is_empty() {
            false
        } else {
            let x0 = ctx.lineas[j]
                .fragmentos
                .iter()
                .map(|f| f.x)
                .fold(f32::INFINITY, f32::min);
            let x1 = ctx.lineas[j]
                .fragmentos
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max);
            columnas_imagen.iter().any(|(ix0, ix1)| {
                x0 >= ix0 - 12.0 && x1 <= ix1 + 12.0
            })
        }
    };
    en_columna
}

/// (v0.97, R152) Cortes de la región en la línea `j`: sin columna,
/// divisoria o marco, hueco mayor que el paso de fila, línea suelta
/// tras la tabla o cierre por regla. Extraído verbatim de
/// `extender_region_pagina`; true = la región se cierra antes de `j`.
/// Registra el hueco de la fila en `huecos_region` si no corta.
/// (v0.97, R152) ¿La línea `j` sigue la rejilla o cae tras una
/// divisoria interna de la misma tabla (no un cambio de tabla)?
/// Extraído verbatim de `corte_region_pagina`; None = corte por marco
/// nuevo, Some((fila_continua, divisoria_interna)) si no corta.
fn divisoria_interna_region(
    ctx: &ContextoPagina,
    i: usize,
    j: usize,
) -> Option<(bool, bool)> {
// (v0.78, R89) La fila continúa la rejilla: ni el
// hueco con padding de celda ni el borde por
// celda cortan la región (ver fila_continua_rejilla).
let fila_continua =
    fila_continua_rejilla(ctx.lineas, &ctx.es_ancla, i, j, ctx.rellenos, ctx.config);
// (v0.47, WD) Divisoria interna de una tabla:
// un nivel ancho entre las dos bases cuya
// rejilla vertical continúa por debajo de él
// (un lado empieza en él o lo cruza y se
// extiende al menos 15 pt hacia abajo) es la
// divisoria entre el encabezado y los datos de
// la MISMA tabla, no un cambio de tabla: los
// cortes por hueco y por línea de un solo
// segmento no se aplican ahí. Sin esto, la
// región se partía entre el encabezado y los
// datos (la boleta: el encabezado de
// calificaciones, con renglones a 2,8-5,3 pt,
// y los datos a 7,8-17 pt, y el hueco entre
// ambos superaba el paso del encabezado). Y el
// lado que continúa tiene que ser una divisoria
// INTERIOR de la rejilla (caer estrictamente
// dentro del vano del nivel), no un lado
// exterior: el borde superior del cuadro de una
// figura, con solo sus dos lados exteriores,
// no es la divisoria de una tabla (Cosmos: el
// cuadro «Hoy» de la figura 7.5 suprimía el
// corte por hueco y la región tragaba la página
// entera como párrafos).
let mut divisoria_interna: bool;
// (v0.47, WD) Doble borde entre dos renglones: el
// borde inferior de una tabla y el borde superior
// de la siguiente son dos reglas horizontales
// anchas entre las dos bases; entre dos filas de
// la misma tabla solo hay una, el separador
// compartido. Sin este corte, al dejar de robar
// la rejilla el cuadro, la región tragaba la
// tabla siguiente (la boleta: entre el final de
// calificaciones y el encabezado de observaciones
// hay dos bordes, y entre la última fila de
// observaciones y Autoridad, otros dos). Y dos
// niveles solo separan dos tablas si el de arriba
// es el borde INFERIOR de un marco y el de abajo
// es el borde SUPERIOR de otro marco: el marco se
// reconoce porque sus lados verticales terminan
// en el borde inferior y empiezan en el superior.
// Una línea suelta dentro del encabezado de una
// tabla (la boleta: la divisoria bajo «CAMPOS
// FORMATIVOS», a 12 pt del borde superior de su
// tabla) no es borde de tabla y no corta, aunque
// haya otra regla encima de ella.
{
    let y_ant = ctx.lineas[j - 1].y;
    let y_sig = ctx.lineas[j].y;
    let mut niveles: Vec<(f32, f32, f32)> = ctx.reglas
        .iter()
        .filter(|r| {
            r.y > y_ant + 1.0
                && r.y < y_sig - 1.0
                && (r.x1 - r.x0) >= 150.0
        })
        .map(|r| (r.y, r.x0, r.x1))
        .collect();
    niveles.sort_by(|a, b| {
        a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    // Niveles distintos (3 pt) con el vano x del
    // grupo: (y, x0 mínimo, x1 máximo).
    let mut grupos: Vec<(f32, f32, f32)> = Vec::new();
    for (y, x0, x1) in niveles {
        if let Some(g) = grupos.last_mut() {
            if y - g.0 <= 3.0 {
                g.1 = g.1.min(x0);
                g.2 = g.2.max(x1);
                continue;
            }
        }
        grupos.push((y, x0, x1));
    }
    // ¿Algún par de niveles seguidos cierra un
    // marco por abajo (un lado vertical termina
    // en él, dentro de su vano) y abre otro por
    // arriba (un lado vertical empieza en él)?
    let doble_borde = grupos.windows(2).any(|par| {
        let (ya, xa0, xa1) = par[0];
        let (yb, xb0, xb1) = par[1];
        let cierra = ctx.reglas_v.iter().any(|v| {
            (v.y1 - ya).abs() <= 1.5
                && v.x >= xa0 - 6.0
                && v.x <= xa1 + 6.0
        });
        let abre = ctx.reglas_v.iter().any(|v| {
            (v.y0 - yb).abs() <= 1.5
                && v.x >= xb0 - 6.0
                && v.x <= xb1 + 6.0
        });
        cierra && abre
    });
    if doble_borde {
        if std::env::var_os("NWISH_DEBUG_REGION").is_some() {
            eprintln!(
                "[region] corte en L{} (region L{}..L{}): doble borde niveles={:?}",
                j,
                i,
                j - 1,
                grupos
                    .iter()
                    .map(|g| (g.0 * 10.0).round() / 10.0)
                    .collect::<Vec<_>>()
            );
        }
        return None;
    }
    // (v0.47, WD) Borde superior de un marco: un
    // solo nivel ancho entre dos renglones en el
    // que EMPIEZAN lados verticales (de al menos
    // 15 pt, los lados de una tabla) sin que
    // ninguno TERMINE es el borde superior de una
    // tabla nueva: lo de arriba es el bloque
    // anterior (título, datos de encabezado), no
    // una fila de la tabla. Sin este corte, la
    // región tragaba el bloque superior junto con
    // la tabla (la boleta: el encabezado
    // SISTEMA/NOMBRE entraba en la tabla de
    // calificaciones). No corta en una divisoria
    // interior: ahí los lados de arriba TERMINAN
    // y los de abajo empiezan. Y el marco tiene
    // que ser de una tabla de 2+ columnas: al
    // menos un lado que empieza en el nivel tiene
    // que caer ESTRICTAMENTE DENTRO del vano del
    // nivel (una divisoria interior, no un borde
    // exterior). Un marco de una sola columna (el
    // borde superior del cuadro de una figura,
    // con solo sus dos lados exteriores) no es
    // una tabla nueva: cortar ahí parte el bloque
    // figura+pie y la mitad sola ya no forma
    // tabla (Cosmos: el cuadro «Hoy» de la
    // figura 7.5, con solo sus lados en 419,9 y
    // 581,9, partía el bloque Pangaea/Hoy). Y no
    // corta si un
    // lado vertical CRUZA el hueco entre los dos
    // renglones (empieza por encima del renglón
    // anterior y termina por debajo del
    // siguiente, a la altura de los fragmentos
    // de la rejilla que la región lleva hasta
    // ahí): ese lado ata los dos renglones a la
    // misma rejilla, y el nivel es interior a
    // la tabla, no su borde superior (la boleta:
    // el borde superior de la casilla FOLIO, a
    // la misma altura que la fila 3er de
    // calificaciones, con los lados de
    // calificaciones cruzando el hueco; y el
    // borde inferior de la fila 3er, con los
    // mismos lados cruzándolo). El vano del
    // nivel no basta para decidirlo: el nivel
    // pertenece a una casilla lateral estrecha
    // mientras la rejilla que lo cruza es la de
    // la tabla principal, fuera de ese vano. Y
    // el vano de los dos renglones tampoco
    // basta: las filas 2do/3er/PROMEDIO son de
    // un solo segmento (solo el marcador «3er»,
    // las celdas van vacías) y su vano no cubre
    // los lados de la tabla; vale el vano de
    // las anclas de la región, que es el vano
    // de la rejilla.
    let (mut xmin_hueco, mut xmax_hueco) =
        (f32::INFINITY, 0.0f32);
    for k in i..=j {
        if k < ctx.lineas.len()
            && (ctx.es_ancla[k] || k == j - 1 || k == j)
        {
            let l = &ctx.lineas[k];
            xmin_hueco = xmin_hueco.min(l.x);
            for f in &l.fragmentos {
                xmin_hueco = xmin_hueco.min(f.x);
                xmax_hueco =
                    xmax_hueco.max(f.x + f.ancho);
            }
        }
    }
    let cruza_hueco = xmin_hueco.is_finite()
        && ctx.reglas_v.iter().any(|v| {
            v.x >= xmin_hueco - 6.0
                && v.x <= xmax_hueco + 6.0
                && v.y0 <= y_ant - 1.5
                && v.y1 >= y_sig + 1.5
        });
    let abre_marco = grupos.iter().any(|(y, xa0, xa1)| {
        let abre = ctx.reglas_v.iter().any(|v| {
            (v.y0 - *y).abs() <= 1.5
                && v.x > *xa0 + 3.0
                && v.x < *xa1 - 3.0
                && v.y1 - v.y0 >= 15.0
        });
        let cierra = ctx.reglas_v.iter().any(|v| {
            (v.y1 - *y).abs() <= 1.5
                && v.x >= *xa0 - 6.0
                && v.x <= *xa1 + 6.0
        });
        abre && !cierra && !cruza_hueco
    });
    if abre_marco && !fila_continua {
        if std::env::var_os("NWISH_DEBUG_REGION").is_some() {
            eprintln!(
                "[region] corte en L{} (region L{}..L{}): borde superior marco niveles={:?}",
                j,
                i,
                j - 1,
                grupos
                    .iter()
                    .map(|g| (g.0 * 10.0).round() / 10.0)
                    .collect::<Vec<_>>()
            );
            // (v0.47, WD, diagnóstico) Verticales
            // que empiezan en cada nivel.
            for (y, xa0, xa1) in &grupos {
                let empieza: Vec<f32> = ctx.reglas_v
                    .iter()
                    .filter(|v| {
                        (v.y0 - *y).abs() <= 1.5
                            && v.x >= *xa0 - 6.0
                            && v.x <= *xa1 + 6.0
                            && v.y1 - v.y0 >= 15.0
                    })
                    .map(|v| (v.x * 10.0).round() / 10.0)
                    .collect();
                eprintln!(
                    "[region] marco nivel={:.1} vano=[{:.1},{:.1}] empiezan={:?}",
                    y, xa0, xa1, empieza
                );
            }
        }
        return None;
    }
}
// (v0.47, WD) La divisoria interna se mide con
// las reglas entre las dos bases (sin el margen
// de 1 pt del doble borde: la divisoria del
// encabezado cae 0,3 pt bajo la última base del
// encabezado) y con la rejilla que continúa por
// debajo de ella.
{
    let y_ant = ctx.lineas[j - 1].y;
    let y_sig = ctx.lineas[j].y;
    divisoria_interna = ctx.reglas.iter().any(|r| {
        r.y > y_ant
            && r.y < y_sig - 1.0
            && (r.x1 - r.x0) >= 150.0
            && ctx.reglas_v.iter().any(|v| {
                v.x > r.x0 + 3.0
                    && v.x < r.x1 - 3.0
                    && v.y1 - r.y >= 15.0
                    && ((v.y0 - r.y).abs() <= 1.5
                        || v.y0 < r.y - 1.5)
            })
    });
    // (v0.47, WD) Y el renglón que sigue a la
    // divisoria tiene que ser del mismo cuerpo que
    // la tabla (no mayor que el mayor de la región
    // + 1 pt): una etiqueta de figura en cuerpo
    // mayor que el texto menudo de la tabla no es
    // una fila más de esa tabla (Cosmos: la tabla
    // «Polvo», en cuerpo 4,1, tragaba las etiquetas
    // «NEBULOSAS…» en 6,2 y el cuerpo siguiente, y
    // salía de 8 filas en vez de 3); los datos de
    // una tabla son del mismo cuerpo que su
    // encabezado o menores.
    if divisoria_interna {
        let mayor_tam = (i..j)
            .map(|k| ctx.lineas[k].tamano)
            .fold(0.0f32, f32::max);
        if ctx.lineas[j].tamano > mayor_tam + 1.0 {
            divisoria_interna = false;
        }
    }
    if divisoria_interna
        && std::env::var_os("NWISH_DEBUG_REGION").is_some()
    {
        eprintln!(
            "[region] divisoria interna en L{} (region L{}..L{})",
            j, i, j - 1
        );
    }
}
    Some((fila_continua, divisoria_interna))
}

/// (v0.97, R152) Cortes por hueco mayor que el paso de fila, línea
/// suelta tras la tabla y cierre por regla horizontal. Extraído
/// verbatim de `corte_region_pagina`; true = corte. Registra el
/// hueco de la fila si no corta.
#[allow(clippy::too_many_arguments)]
fn corte_por_hueco_region(
    ctx: &ContextoPagina,
    i: usize,
    j: usize,
    fila_continua: bool,
    divisoria_interna: bool,
    huecos_region: &mut Vec<f32>,
) -> bool {
let hueco_y = ctx.lineas[j].y - ctx.lineas[j - 1].y;
// Mediana del paso de la región (si ya hay muestras):
// un hueco mucho mayor que el paso es un cambio de
// párrafo, no una fila más (p. ej. la fecha tras la
// última fila de la tabla, a 27 pt de un paso de 14).
let mut huecos_ord = huecos_region.clone();
huecos_ord
    .sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
// Paso de fila de la región: el hueco MAYOR de los
// vistos. Los pasos entre filas son siempre mayores
// que las sub-líneas dentro de una fila, y en una
// región joven (una sola fila) la mediana la dominan
// los huecos pequeños y rompería la tabla en filas
// cuya primera línea es de un solo segmento (p. ej.
// el título de una ponencia).
// Límite de hueco de la región: 1.8× el paso de
// fila, con tope de 30 pt. Un hueco mayor es un
// cambio de párrafo, no una fila más.
let limite_hueco = match huecos_ord.last().copied() {
    Some(m) if huecos_ord.len() >= 2 => (1.8 * m).min(30.0),
    _ => 30.0,
};
// (v0.61, R16b) Encabezado tras un hueco grande:
// el renglón siguiente es de un solo segmento y
// estrecho, empieza en un inicio de segmento de
// la región, tiene su mismo tamaño y le sigue un
// renglón ancla en esas columnas: es la última
// línea del encabezado de la misma tabla, no un
// cambio de párrafo (OmniDocBench Table 1: hueco
// 13,8 entre las líneas del encabezado; el límite
// 7,1 venía del paso interno del encabezado, no
// del paso de fila, que es 12,5). El renglón
// suelto tras una tabla no cumple esto: tras él
// viene cuerpo, no un ancla en las columnas de
// la región.
let sigue_tabla = j + 1 < ctx.lineas.len()
    && ctx.es_ancla[j + 1]
    && {
        let x_j = ctx.lineas[j]
            .fragmentos
            .iter()
            .map(|f| f.x)
            .fold(f32::INFINITY, f32::min);
        let ancho_j = ctx.lineas[j]
            .fragmentos
            .iter()
            .map(|f| f.x + f.ancho)
            .fold(0.0f32, f32::max)
            - x_j;
        let un_segmento =
            segmentos_de_linea(
                &ctx.lineas[j],
                ctx.config.hueco_segmento_min_pt,
            )
            .len()
                == 1;
        let en_columna_region =
            (i..j).any(|k| {
                segmentos_de_linea(
                    &ctx.lineas[k],
                    ctx.config.hueco_segmento_min_pt,
                )
                .iter()
                .any(|(x, _)| (*x - x_j).abs() <= 2.0)
            });
        let tam_region = ctx.lineas[i..j]
            .iter()
            .map(|l| l.tamano)
            .fold(0.0f32, f32::max);
        let mismo_tam =
            (ctx.lineas[j].tamano - tam_region).abs()
                <= 1.0;
        let paso_sig =
            ctx.lineas[j + 1].y - ctx.lineas[j].y;
        let ancla_en_region =
            segmentos_de_linea(
                &ctx.lineas[j + 1],
                ctx.config.hueco_segmento_min_pt,
            )
            .iter()
            .any(|(x, _)| {
                (i..=j).any(|k| {
                    segmentos_de_linea(
                        &ctx.lineas[k],
                        ctx.config.hueco_segmento_min_pt,
                    )
                    .iter()
                    .any(|(x2, _)| {
                        (*x2 - *x).abs() <= 6.0
                    })
                })
            });
        un_segmento
            && ancho_j <= 120.0
            && en_columna_region
            && mismo_tam
            && ancla_en_region
            && paso_sig <= 30.0
    };
if hueco_y > limite_hueco
    && !divisoria_interna
    && !sigue_tabla
    && !fila_continua
    && !es_flujo_dos_columnas(
        ctx.lineas,
        &ctx.es_ancla,
        i,
        j,
        ctx.ancho_pagina,
        ctx.config,
    )
{
    // Excepción: bloque de dos columnas (firmas),
    // donde la última línea se separa con un hueco
    // grande por el espacio de la firma.
    let sigue_dos_col = hueco_y < 80.0
        && canal_dos_columnas(&ctx.lineas[i..j], ctx.config).is_some()
        && {
            let segs = segmentos_de_linea(&ctx.lineas[j], ctx.config.hueco_segmento_min_pt);
            if segs.len() != 2 {
                false
            } else {
                let (c0, c1) =
                    canal_dos_columnas(&ctx.lineas[i..j], ctx.config).unwrap();
                let fin_izq = segs[0]
                    .1
                    .iter()
                    .map(|f| f.x + f.ancho)
                    .fold(0.0f32, f32::max);
                fin_izq < c1 && segs[1].0 > c0
            }
        };
    if !sigue_dos_col {
        if std::env::var_os("NWISH_DEBUG_REGION").is_some() {
            eprintln!(
                "[region] corte en L{} (region L{}..L{}): hueco {:.1} > limite {:.1}",
                j,
                i,
                j - 1,
                hueco_y,
                limite_hueco
            );
        }
        return true;
    }
}
// Una línea de un solo segmento tras un hueco mayor
// que el paso de fila no es una fila de tabla: es un
// párrafo suelto (la fecha tras la tabla). El paso de
// fila es el hueco MAYOR de la región: los pasos
// entre filas son siempre mayores que las sub-líneas
// dentro de una fila, y en una región joven (una sola
// fila) la mediana la dominan los huecos pequeños.
// (v0.47, WD) El corte solo se aplica a un renglón
// ESTRECHO (80 pt como mucho) o que cae en una
// columna que la región ya usa (su inicio coincide
// con el de un segmento de la región, a 2 pt): un
// renglón ancho de un solo segmento que NO cae en
// columna es el título del bloque (la boleta:
// «BOLETA DE EVALUACIÓN», 120-145 pt, a 3,2-3,4 pt
// de la columna más cercana, tras un hueco de 14,5
// pt sobre un paso de 8,8, y la región se partía
// ahí en pp. 7-12 y no en pp. 1-6), no un párrafo
// suelto; un resto suelto es estrecho (la fecha
// tras una tabla, la continuación de una columna:
// Cosmos, «Tierra y el Sol).», 54 pt, tras un
// hueco de 11,7 sobre un paso de 6,8) o cae en
// columna (Cosmos, «supernovas muy distantes a
// la», 122 pt pero en la columna de la región, y
// sin el corte la región tragaba el recuadro y se
// perdía su tabla).
if !ctx.es_ancla[j] {
    if let Some(mayor) = huecos_ord.last().copied() {
        let ancho_j = ctx.lineas[j]
            .fragmentos
            .iter()
            .map(|f| f.x + f.ancho)
            .fold(0.0f32, f32::max)
            - ctx.lineas[j]
                .fragmentos
                .iter()
                .map(|f| f.x)
                .fold(f32::INFINITY, f32::min);
        let x_j = ctx.lineas[j]
            .fragmentos
            .iter()
            .map(|f| f.x)
            .fold(f32::INFINITY, f32::min);
        // (v0.47, WD) Inicios de SEGMENTO, no de
        // fragmento: un fragmento es un racimo de
        // glifos dentro de una palabra («EMA» de
        // «SISTEMA», a 235,0) y coincide por azar
        // con el título centrado (233,3); el inicio
        // de un segmento es el inicio de un tramo de
        // texto tras un hueco, y es lo que marca una
        // columna.
        let en_columna_region = {
            let segs_j = segmentos_de_linea(
                &ctx.lineas[j],
                ctx.config.hueco_segmento_min_pt,
            );
            let x_seg_j = segs_j
                .first()
                .map(|(x, _)| *x)
                .unwrap_or(x_j);
            (i..j).any(|k| {
                segmentos_de_linea(
                    &ctx.lineas[k],
                    ctx.config.hueco_segmento_min_pt,
                )
                .iter()
                .any(|(x, _)| (*x - x_seg_j).abs() <= 2.0)
            })
        };
        if huecos_ord.len() >= 2
            && hueco_y > 1.3 * mayor
            && (ancho_j <= 80.0 || en_columna_region)
            && !divisoria_interna
            && !sigue_tabla
            && !es_flujo_dos_columnas(
                ctx.lineas,
                &ctx.es_ancla,
                i,
                j,
                ctx.ancho_pagina,
                ctx.config,
            )
        {
            if std::env::var_os("NWISH_DEBUG_REGION").is_some() {
                eprintln!(
                    "[region] corte en L{} (region L{}..L{}): 1-seg hueco {:.1} > 1.3*{:.1}",
                    j,
                    i,
                    j - 1,
                    hueco_y,
                    mayor
                );
            }
            return true;
        }
    }
}
// (v0.61, R16) Cierre de tabla: una línea de un solo
// segmento a todo lo ancho tras una regla horizontal
// que cierra la tabla no es una fila: es el párrafo
// que sigue a la tabla. La regla es el borde
// inferior dibujado (cubre el vano de las anclas) y
// la línea es texto corrido (un segmento que cubre
// el vano entero, no una fila, que lleva un segmento
// por columna). Sin esto, el cierre de oficio-1
// («Con estos tres capítulos…») se pegaba en la
// última celda de «Pares de apriete». Una fila de
// una sola celda no dispara el corte: no cubre el
// vano entero.
if !ctx.es_ancla[j] && j > i {
    let segs_j = segmentos_de_linea(
        &ctx.lineas[j],
        ctx.config.hueco_segmento_min_pt,
    );
    if segs_j.len() == 1 {
        let (mut smin, mut smax) = (f32::INFINITY, 0.0f32);
        let mut n_ancla = 0usize;
        for k in i..j {
            if ctx.es_ancla[k] {
                n_ancla += 1;
                for f in &ctx.lineas[k].fragmentos {
                    smin = smin.min(f.x);
                    smax = smax.max(f.x + f.ancho);
                }
            }
        }
        if n_ancla >= 2 && smin.is_finite() {
            let x0_j = ctx.lineas[j]
                .fragmentos
                .iter()
                .map(|f| f.x)
                .fold(f32::INFINITY, f32::min);
            let x1_j = ctx.lineas[j]
                .fragmentos
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max);
            let ancho_vano = smax - smin;
            let cierra_tabla = x0_j <= smin + 6.0
                && x1_j - x0_j >= 0.8 * ancho_vano
                && ctx.reglas.iter().any(|r| {
                    r.y > ctx.lineas[j - 1].y
                        && r.y < ctx.lineas[j].y
                        && r.x0 <= smin + 6.0
                        && r.x1 >= smax - 6.0
                });
            if cierra_tabla {
                if std::env::var_os("NWISH_DEBUG_REGION")
                    .is_some()
                {
                    eprintln!(
                        "[region] corte en L{} (region L{}..L{}): cierre de tabla por regla",
                        j, i, j - 1
                    );
                }
                return true;
            }
        }
    }
}
huecos_region.push(hueco_y);
    false
}

fn corte_region_pagina(
    ctx: &ContextoPagina,
    i: usize,
    j: usize,
    en_columna: bool,
    huecos_region: &mut Vec<f32>,
) -> bool {
    if j > i {
        if !en_columna {
            if std::env::var_os("NWISH_DEBUG_REGION").is_some() {
                let texto: String = ctx.lineas[j]
                    .fragmentos
                    .iter()
                    .map(|f| f.texto.as_str())
                    .collect::<Vec<_>>()
                    .join("");
                // (v0.47, WD, diagnóstico) Span de anclas de
                // la región, para ver por qué falla el vano.
                let (mut smin, mut smax) =
                    (f32::INFINITY, 0.0f32);
                for k in i..j {
                    if ctx.es_ancla[k] {
                        for f in &ctx.lineas[k].fragmentos {
                            smin = smin.min(f.x);
                            smax = smax.max(f.x + f.ancho);
                        }
                    }
                }
                eprintln!(
                    "[region] corte en L{} (region L{}..L{}): sin columna x0={:.1} span_anclas=[{:.1},{:.1}] frags={:?} {:?}",
                    j,
                    i,
                    j - 1,
                    ctx.lineas[j].x,
                    smin,
                    smax,
                    ctx.lineas[j]
                        .fragmentos
                        .iter()
                        .map(|f| (f.x, f.ancho))
                        .collect::<Vec<_>>(),
                    texto.chars().take(50).collect::<String>()
                );
            }
            return true;
        }
        // (v0.97, R152) Fila continua y divisoria interna.
        let Some((fila_continua, divisoria_interna)) =
            divisoria_interna_region(ctx, i, j)
        else {
            return true;
        };
        // (v0.97, R152) Cortes por hueco y cierre de tabla.
        if corte_por_hueco_region(
            ctx,
            i,
            j,
            fila_continua,
            divisoria_interna,
            huecos_region,
        ) {
            return true;
        }
    }
    false
}

fn extender_region_pagina(ctx: &ContextoPagina, i: usize) -> usize {
    let mut j = i;
    // (v0.97, R152) Columnas de imagen sobre el ancla.
    let columnas_imagen = columnas_imagen_region(ctx, i);
    // Huecos entre líneas consecutivas de la región, para saber
    // cuál es el paso normal de sus filas.
    let mut huecos_region: Vec<f32> = Vec::new();
    while j < ctx.lineas.len() {
        // (v0.97, R152) Pertenencia de la línea a la región.
        let en_columna = linea_en_columna_region(ctx, i, j, &columnas_imagen);
        // (v0.97, R152) Cortes de la región.
        if corte_region_pagina(ctx, i, j, en_columna, &mut huecos_region) {
            break;
        }
        j += 1;
    }
        j
}

/// (v0.97, R152) Una subregión de la región: destino (tabla,
/// columnas o párrafos degradados) y emisión de sus bloques.
/// Extraído verbatim de `procesar_region_pagina`.
#[allow(clippy::too_many_arguments)]
/// (v0.97, R152) Subregión degradada a párrafos (DestinoRegion::Ninguna).
/// Extraído verbatim de `procesar_subregion_pagina`.
fn subregion_degradada_pagina(
    ctx: &ContextoPagina,
    estado: &mut EstadoPagina,
    j: usize,
    region: &[Linea],
    titulo_candidato: Option<Linea>,
) {
    if let Some(cand) = titulo_candidato {
        let antes = antes_tras_tabla_pagina(ctx.tam_cuerpo, estado.prev_fin, &cand);
        estado.bloques.extend(lineas_a_parrafos(
            std::slice::from_ref(&cand),
            estado.listas,
            estado.muestras_paso,
            estado.muestras_despues,
            estado.muestras_despues_lista,
            estado.primera_info,
            Some((region[0].y, region[0].tamano, false)),
            ctx.ancho_pagina / 2.0,
            ctx.factor_paso,
            antes,
            ctx.degradados,
            ctx.rellenos,
            ctx.bordes_imagen,
            ctx.margenes,
            ctx.config,
            ctx.tam_cuerpo,
        ));
        estado.prev_fin = Some((cand.y, cand.tamano, false));
    }
    estado.reporte.regiones_degradadas += 1;
    let antes = antes_tras_tabla_pagina(ctx.tam_cuerpo, estado.prev_fin, &region[0]);
    estado.bloques.extend(lineas_a_parrafos(
        region,
        estado.listas,
        estado.muestras_paso,
        estado.muestras_despues,
        estado.muestras_despues_lista,
        estado.primera_info,
        ctx.lineas.get(j).map(|l| (l.y, l.tamano, false)),
        ctx.ancho_pagina / 2.0,
        ctx.factor_paso,
        antes,
        ctx.degradados,
        ctx.rellenos,
        ctx.bordes_imagen,
        ctx.margenes,
        ctx.config,
        ctx.tam_cuerpo,
    ));
    if let Some(ult) = region.last() {
        estado.prev_fin = Some((ult.y, ult.tamano, false));
    }
    }

    /// (v0.97, R152) Subregión de texto corrido en columnas
/// (DestinoRegion::Columnas): cada columna como párrafos en orden de
/// lectura. Extraído verbatim de `procesar_subregion_pagina`.
fn subregion_columnas_pagina(
    ctx: &ContextoPagina,
    estado: &mut EstadoPagina,
    j: usize,
    region: &[Linea],
    cols: Vec<Vec<Linea>>,
    titulo_candidato: Option<Linea>,
) {
    // Texto corrido a dos columnas (v0.20): cada columna
    // sale como párrafos en orden de lectura (izquierda
    // y luego derecha). La candidata a título, si la
    // hay, sale antes como párrafo normal.
    if let Some(cand) = titulo_candidato {
        let antes = antes_tras_tabla_pagina(ctx.tam_cuerpo, estado.prev_fin, &cand);
        estado.bloques.extend(lineas_a_parrafos(
            std::slice::from_ref(&cand),
            estado.listas,
            estado.muestras_paso,
            estado.muestras_despues,
            estado.muestras_despues_lista,
            estado.primera_info,
            Some((region[0].y, region[0].tamano, false)),
            ctx.ancho_pagina / 2.0,
            ctx.factor_paso,
            antes,
            ctx.degradados,
            ctx.rellenos,
            ctx.bordes_imagen,
            ctx.margenes,
            ctx.config,
            ctx.tam_cuerpo,
        ));
        estado.prev_fin = Some((cand.y, cand.tamano, false));
    }
    estado.reporte.columnas_texto += 1;
    // (v0.31) Sección real a N columnas: los párrafos
    // de las columnas van dentro de una sección Word
    // a N columnas (w:cols) en vez de a una columna a
    // todo lo ancho; al terminar se vuelve a 1 columna.
    // (v0.39) Antes solo con exactamente 2 columnas
    // ("el caso del libro"); con más se apilaban los
    // párrafos a todo lo ancho y la página salía
    // aplanada (Cosmos p150: 3 columnas estrechas
    // convertidas en 3 párrafos anchos apilados).
    // Solo si TODAS las columnas llevan flujo (ver
    // todas_columnas_con_flujo): una columna extraña
    // corta (el pie de una figura en la columna
    // lateral) no convierte el cuerpo en 3 columnas.
    let n_columnas = cols.len();
    let seccion_columnas =
        n_columnas >= 2 && todas_columnas_con_flujo(&cols);
    if seccion_columnas {
        // El hueco de la sección es el menor entre
        // columnas consecutivas (w:cols lleva un solo
        // espacio para todas).
        let espacio = cols
            .windows(2)
            .map(|w| hueco_entre_columnas(&w[0], &w[1]))
            .fold(f32::INFINITY, f32::min);
        let espacio = if espacio.is_finite() { espacio } else { 18.0 };
        let y_abre = cols[0].first().map(|l| l.y - 0.5).unwrap_or(region[0].y);
        estado.bloques.push((
            Bloque::CambioColumnas {
                num: n_columnas as u32,
                espacio_pt: espacio,
                ancho_pt: ctx.ancho_pagina,
                alto_pt: ctx.alto_pagina,
                minimo: false,
            },
            y_abre,
        ));
    }
    // (v0.42, punto 3) Reapertura tras figura: si la
    // sección completa se vetó por una columna corta
    // (pie de figura en columna lateral), se reabre
    // solo el tramo donde el cuerpo sigue siendo
    // multicolumna (ver reapertura_tras_figura). Sin
    // tramo no se inventa ninguna sección: si el
    // cuerpo que sigue es de una columna, sale a una
    // columna como antes.
    let reapertura = if seccion_columnas {
        None
    } else {
        reapertura_tras_figura(&cols)
    };
    let mut primero = true;
    // Lotes de párrafos por columna, en orden de
    // emisión (los mismos que antes; solo se recogen
    // para poder insertar la reapertura).
    let mut lotes: Vec<Vec<(Bloque, f32)>> = Vec::new();
    for col in &cols {
        let antes = if primero {
            antes_tras_tabla_pagina(ctx.tam_cuerpo, estado.prev_fin, &col[0])
        } else {
            0.0
        };
        lotes.push(lineas_a_parrafos(
            col,
            estado.listas,
            estado.muestras_paso,
            estado.muestras_despues,
            estado.muestras_despues_lista,
            estado.primera_info,
            ctx.lineas.get(j).map(|l| (l.y, l.tamano, false)),
            ctx.ancho_pagina / 2.0,
            ctx.factor_paso,
            antes,
            ctx.degradados,
            ctx.rellenos,
            ctx.bordes_imagen,
            ctx.margenes,
            ctx.config,
            ctx.tam_cuerpo,
        ));
        if let Some(ult) = col.last() {
            estado.prev_fin = Some((ult.y, ult.tamano, false));
        }
        primero = false;
    }
    // Párrafo del tramo de reapertura: de una columna
    // fuerte (las débiles —pies— nunca entran) cuya
    // última baseline se adentra ≥40 pt en el tramo
    // y que empieza antes de que el tramo termine.
    // Un párrafo que solo roza el inicio del tramo
    // (termina justo al empezar) no es del tramo.
    // La sección se abre antes del primer párrafo
    // del tramo y se cierra tras el último: el
    // escritor adosa el sectPr al último párrafo
    // del tramo (ver docx_salida.rs, v0.36). Si el
    // tramo tiene un solo párrafo no se abre nada:
    // una sección de N columnas con un solo párrafo
    // lo estrecharía sin necesidad.
    let (idx_abrir, idx_cerrar, y_abre_tramo, y_cierra_tramo) =
        match &reapertura {
            Some((fuertes, _, y_ini, y_fin)) => {
                let en_tramo =
                    |lote: usize, b: &Bloque, y: f32| -> bool {
                        if !fuertes.contains(&lote) {
                            return false;
                        }
                        // Solo cuerpo: un pie o un
                        // párrafo vacío no abre ni
                        // cierra el tramo (ver
                        // es_parrafo_tramo).
                        if !es_parrafo_tramo(b) {
                            return false;
                        }
                        let fin_y = match b {
                            Bloque::Parrafo { fin, .. } => fin.0,
                            _ => y,
                        };
                        fin_y >= *y_ini + 40.0 && y <= *y_fin
                    };
                let mut primero_tramo: Option<((usize, usize), f32)> =
                    None;
                let mut ultimo_tramo: Option<((usize, usize), f32)> =
                    None;
                for (li, lote) in lotes.iter().enumerate() {
                    for (pi, (b, y)) in lote.iter().enumerate() {
                        if en_tramo(li, b, *y) {
                            if primero_tramo.is_none() {
                                primero_tramo =
                                    Some(((li, pi), *y));
                            }
                            let fin_y = match b {
                                Bloque::Parrafo { fin, .. } => fin.0,
                                _ => *y,
                            };
                            ultimo_tramo =
                                Some(((li, pi), fin_y));
                        }
                    }
                }
                match (primero_tramo, ultimo_tramo) {
                    (Some((p, y_abre)), Some((u, y_fin_tramo)))
                        if p != u =>
                    {
                        (Some(p), Some(u), y_abre, y_fin_tramo)
                    }
                    _ => (None, None, 0.0, 0.0),
                }
            }
            None => (None, None, 0.0, 0.0),
        };
    for (li, lote) in lotes.into_iter().enumerate() {
        for (pi, (b, y)) in lote.into_iter().enumerate() {
            if idx_abrir == Some((li, pi)) {
                let (fuertes, espacio, _, _) =
                    reapertura.as_ref().unwrap();
                estado.bloques.push((
                    Bloque::CambioColumnas {
                        num: fuertes.len() as u32,
                        espacio_pt: *espacio,
                        ancho_pt: ctx.ancho_pagina,
                        alto_pt: ctx.alto_pagina,
                        minimo: false,
                    },
                    y_abre_tramo - 0.5,
                ));
            }
            estado.bloques.push((b, y));
            if idx_cerrar == Some((li, pi)) {
                estado.bloques.push((
                    Bloque::CambioColumnas {
                        num: 1,
                        espacio_pt: 18.0,
                        ancho_pt: ctx.ancho_pagina,
                        alto_pt: ctx.alto_pagina,
                        minimo: false,
                    },
                    y_cierra_tramo + 0.5,
                ));
            }
        }
    }
    if seccion_columnas {
        let y_cierra = region.last().map(|l| l.y + 0.5).unwrap_or(region[0].y);
        estado.bloques.push((
            Bloque::CambioColumnas {
                num: 1,
                espacio_pt: 18.0,
                ancho_pt: ctx.ancho_pagina,
                alto_pt: ctx.alto_pagina,
                minimo: false,
            },
            y_cierra,
        ));
    }
    if let Some(ult) = region.last() {
        estado.prev_fin = Some((ult.y, ult.tamano, false));
    }
}

fn procesar_subregion_pagina(
    ctx: &ContextoPagina,
    estado: &mut EstadoPagina,
    i: usize,
    j: usize,
    idx_sub: usize,
    sub_vec: Vec<Linea>,
    titulo_candidato: &Option<Linea>,
    previas_banda: &[Linea],
) {
    let es_primera = idx_sub == 0;
    let titulo_candidato = if es_primera {
        titulo_candidato.clone()
    } else {
        None
    };
    let region_vec = sub_vec;
    let region: &[Linea] = &region_vec;
    if std::env::var_os("NWISH_DEBUG_REGION").is_some() {
        let primera: String = region
            .first()
            .map(|l| {
                l.fragmentos
                    .iter()
                    .map(|f| f.texto.as_str())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default();
        let ultima: String = region
            .last()
            .map(|l| {
                l.fragmentos
                    .iter()
                    .map(|f| f.texto.as_str())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default();
        eprintln!(
            "[region] region L{}..L{} ({} lineas) {:?} -> {:?}",
            i,
            j.saturating_sub(1),
            region.len(),
            primera.chars().take(40).collect::<String>(),
            ultima.chars().take(40).collect::<String>()
        );
    }
    let y_region = region[0].y;
    // (v0.85, R126) Las previas de banda solo encabezan
    // la región si esta se clasifica como flujo en
    // columnas: ante una tabla real serían celdas
    // inventadas (medido sin esta guarda: pesado
    // presentes 94,6→94,3%). Sonda de clasificación
    // sin efectos (las muestras se truncan) y llamada
    // real sobre la región elegida; si no es columnas,
    // las previas salen como párrafos antes, como
    // antes de R126.
    let mut region_con_previas: Vec<Linea> = Vec::new();
    let destino = if es_primera && !previas_banda.is_empty() {
        let n_muestras = estado.muestras_interlineado.len();
        let sonda = region_a_tabla(
            region,
            &ctx.columnas,
            ctx.ancho_pagina,
            ctx.reglas,
            ctx.reglas_v,
            ctx.rellenos,
            ctx.degradados,
            titulo_candidato.clone(),
            estado.muestras_interlineado,
            ctx.bandas_pagina,
            ctx.config,
        );
        estado.muestras_interlineado.truncate(n_muestras);
        if matches!(sonda, DestinoRegion::Columnas(_)) {
            region_con_previas.extend(previas_banda.iter().cloned());
            region_con_previas.extend_from_slice(region);
            region_a_tabla(
                &region_con_previas,
                &ctx.columnas,
                ctx.ancho_pagina,
                ctx.reglas,
                ctx.reglas_v,
                ctx.rellenos,
                ctx.degradados,
                titulo_candidato.clone(),
                estado.muestras_interlineado,
                ctx.bandas_pagina,
                ctx.config,
            )
        } else {
            let antes = antes_tras_tabla_pagina(ctx.tam_cuerpo, estado.prev_fin, &previas_banda[0]);
            estado.bloques.extend(lineas_a_parrafos(
                &previas_banda,
                estado.listas,
                estado.muestras_paso,
                estado.muestras_despues,
                estado.muestras_despues_lista,
                estado.primera_info,
                Some((region[0].y, region[0].tamano, true)),
                ctx.ancho_pagina / 2.0,
                ctx.factor_paso,
                antes,
                ctx.degradados,
                ctx.rellenos,
                ctx.bordes_imagen,
                ctx.margenes,
                ctx.config,
                ctx.tam_cuerpo,
            ));
            if let Some(ult) = previas_banda.last() {
                estado.prev_fin = Some((ult.y, ult.tamano, false));
            }
            sonda
        }
    } else {
        region_a_tabla(
            region,
            &ctx.columnas,
            ctx.ancho_pagina,
            ctx.reglas,
            ctx.reglas_v,
            ctx.rellenos,
            ctx.degradados,
            if es_primera { titulo_candidato.clone() } else { None },
            estado.muestras_interlineado,
            ctx.bandas_pagina,
            ctx.config,
        )
    };
    match destino {
        DestinoRegion::Tabla(tabla) => {
            // Si la candidata no se aceptó como título, sale
            // como párrafo normal antes de la tabla.
            let aceptado =
                matches!(&tabla, Bloque::Tabla { titulo: Some(_), .. });
            if !aceptado {
                if let Some(cand) = titulo_candidato {
                    let antes = antes_tras_tabla_pagina(ctx.tam_cuerpo, estado.prev_fin, &cand);
                    estado.bloques.extend(lineas_a_parrafos(
                        std::slice::from_ref(&cand),
                        estado.listas,
                        estado.muestras_paso,
                        estado.muestras_despues,
                        estado.muestras_despues_lista,
                        estado.primera_info,
                        Some((region[0].y, region[0].tamano, true)),
                        ctx.ancho_pagina / 2.0,
                        ctx.factor_paso,
                        antes,
                        ctx.degradados,
                        ctx.rellenos,
                        ctx.bordes_imagen,
                        ctx.margenes,
                        ctx.config,
                        ctx.tam_cuerpo,
                    ));
                    estado.prev_fin = Some((cand.y, cand.tamano, false));
                }
            }
            estado.reporte.tablas += 1;
            if let Bloque::Tabla { filas, .. } = &tabla {
                estado.reporte.filas_tabla += filas.len();
            }
            estado.bloques.push((tabla, y_region));
            if let Some(ult) = region.last() {
                estado.prev_fin = Some((ult.y, ult.tamano, true));
            }
        }
        DestinoRegion::Columnas(cols) => {
            subregion_columnas_pagina(ctx, estado, j, region, cols, titulo_candidato);
        }
        DestinoRegion::Ninguna => {
            subregion_degradada_pagina(ctx, estado, j, region, titulo_candidato);
        }
    }
}

fn procesar_region_pagina(
    ctx: &ContextoPagina,
    estado: &mut EstadoPagina,
    i: usize,
) -> usize {
    // (v0.97, R152) Candidata a título y previas al ancla.
    let (titulo_candidato, previa, previas_banda) =
        apartar_previas_region(ctx, estado, i);
    // (v0.97, R152) Extensión de la región.
    let j = extender_region_pagina(ctx, i);
    // (v0.47, WB-4) La previa, si la hay, encabeza la región.
    let mut region_vec: Vec<Linea> = Vec::with_capacity(j - i + 1);
    if let Some(p) = previa {
        region_vec.push(p);
    }
    region_vec.extend_from_slice(&ctx.lineas[i..j]);
    // (v0.62, R25) Una sola línea con varios segmentos no
    // es una región de tabla: es una línea suelta de
    // rótulos (los de las figuras del apéndice) o un
    // fragmento suelto. Sin esta guarda, cada una contaba
    // como «región degradada» (40 de las 46 de
    // OmniDocBench) aunque su salida correcta ya son
    // párrafos. Vuelve al texto pendiente con su candidata
    // a título, si la hay, delante.
    if region_vec.len() < 2 {
        estado.texto_pendiente.extend(previas_banda);
        if let Some(cand) = titulo_candidato {
            estado.texto_pendiente.push(cand);
        }
        estado.texto_pendiente.extend(region_vec);
        return j;
    }
    // (v0.82, R113) Región mixta cuerpo+tabla: se parte
    // por banda y cada parte sigue su camino; si no es
    // mixta, una sola subregión como antes.
    let subregiones: Vec<Vec<Linea>> =
        partir_region_mixta(&region_vec, ctx.bandas_pagina, ctx.config)
            .unwrap_or_else(|| vec![region_vec.clone()]);
    for (idx_sub, sub_vec) in subregiones.into_iter().enumerate() {
        procesar_subregion_pagina(
            ctx,
            estado,
            i,
            j,
            idx_sub,
            sub_vec,
            &titulo_candidato,
            &previas_banda,
        );
    }
    j
}

fn reconstruir_pagina(
    lineas: &[Linea],
    ancho_pagina: f32,
    // Alto de la página en espacio de visualización (v0.31): el
    // cambio de columnas lleva el tamaño de la página en su sectPr.
    alto_pagina: f32,
    reglas: &[crate::pdf_entrada::ReglaHorizontal],
    reglas_v: &[crate::pdf_entrada::ReglaVertical],
    rellenos: &[crate::pdf_entrada::Relleno],
    degradados: &[crate::pdf_entrada::Degradado],
    // Rectángulos de las imágenes de la página (v0.18): ver
    // lineas_a_parrafos.
    bordes_imagen: &[(f32, f32, f32, f32)],
    // Márgenes del documento para la sangría derecha.
    margenes: (f32, f32, f32, f32),
    estado_listas: &mut EstadoListas,
    muestras_interlineado: &mut Vec<(f32, f32)>,
    muestras_paso: &mut Vec<(f32, f32)>,
    muestras_despues: &mut Vec<(f32, f32)>,
    muestras_despues_lista: &mut Vec<(f32, f32)>,
    primera_info: &mut Option<(f32, f32)>,
    // Página de diapositiva: no se detectan tablas; todo el texto
    // sale como párrafos en orden de lectura (las "tablas" que se
    // detectaban por alineación eran cajas de texto partidas en
    // celdas estrechas que no cabían en la página).
    sin_tablas: bool,
    config: &Config,
    // (v0.78, R91) Cajas de fondo oscuro dibujado de la página
    // (paneles y píldoras con relleno, en coordenadas del PDF):
    // el texto claro que cae sobre ellas conserva su color en el
    // post-pase de texto claro, porque el dibujo es su fondo y se
    // emite detrás del texto. Sin esto, el primer post-pase (que
    // corre antes de que las formas existan como bloques)
    // oscurecía el título blanco sobre su panel azul.
    cajas_fondo: &[(f32, f32, f32, f32)],
    // (v0.82, R112) Bandas de columna del cuerpo de la página
    // entera (antes de partir en grupos de columna).
    bandas_pagina: &[(f32, f32)],
) -> (Vec<(Bloque, f32)>, ReporteReconstruccion) {
    // (v0.97, R152) Orden de líneas y tamaño del cuerpo.
    let (lineas_cow, tam_cuerpo) = lineas_ordenadas_pagina(lineas, sin_tablas, config);
    let lineas: &[Linea] = &lineas_cow;
    // (v0.97, R152) Tarjetas de degradado y de rectángulo sólido.
    let (degradados_cow, rellenos_cow, mut cajas_tarjeta) = filtrar_tarjetas_pagina(
        lineas,
        rellenos,
        degradados,
        bordes_imagen,
        ancho_pagina,
        alto_pagina,
        sin_tablas,
    );
    // (v0.97, R152) Columnas, anclas y paso de renglón.
    let (columnas, es_ancla, factor_paso) = columnas_y_paso_pagina(lineas, config);
    // (v0.97, R152) Contexto y estado de la página: lo que antes eran
    // parámetros y variables sueltas del bucle de regiones.
    let ctx = ContextoPagina {
        lineas,
        ancho_pagina,
        alto_pagina,
        reglas,
        reglas_v,
        rellenos: &rellenos_cow,
        degradados: &degradados_cow,
        bordes_imagen,
        margenes,
        sin_tablas,
        config,
        cajas_fondo,
        bandas_pagina,
        tam_cuerpo,
        factor_paso,
        columnas,
        es_ancla,
    };
    let mut estado = EstadoPagina {
        bloques: Vec::new(),
        texto_pendiente: Vec::new(),
        prev_fin: None,
        reporte: ReporteReconstruccion::default(),
        listas: estado_listas,
        muestras_interlineado,
        muestras_paso,
        muestras_despues,
        muestras_despues_lista,
        primera_info,
    };

    // Recorre las líneas: regiones de tabla y texto normal. En una
    // diapositiva no hay regiones: todo va al texto pendiente.
    let mut i = 0;
    while i < ctx.lineas.len() {
        if !ctx.sin_tablas && ctx.es_ancla[i] {
            i = procesar_region_pagina(&ctx, &mut estado, i);
        } else {
            estado.texto_pendiente.push(ctx.lineas[i].clone());
            i += 1;
        }
    }
    if !estado.texto_pendiente.is_empty() {
        let antes = antes_tras_tabla_pagina(ctx.tam_cuerpo, estado.prev_fin, &estado.texto_pendiente[0]);
        estado.bloques.extend(lineas_a_parrafos(
            &estado.texto_pendiente,
            estado.listas,
            estado.muestras_paso,
            estado.muestras_despues,
            estado.muestras_despues_lista,
            estado.primera_info,
            None,
            ctx.ancho_pagina / 2.0,
            ctx.factor_paso,
            antes,
            ctx.degradados,
            ctx.rellenos,
            ctx.bordes_imagen,
            ctx.margenes,
            ctx.config,
            ctx.tam_cuerpo,
        ));
    }
    // Texto claro sin fondo (v0.21): el sombreado por relleno ya se
    // asignó en parrafo_de_lineas y en las celdas; lo que queda claro
    // sin fondo se oscurece aquí para que se lea.
    // (v0.46, WF) REGLA 3 (revisada tras el render LO: el sombreado
    // pintaba la caja del párrafo por encima de la franja azul que
    // vive detrás del título de la contraportada y la tapaba): un
    // texto claro sobre un relleno que cubre casi toda la página
    // conserva su color porque el relleno ES el fondo de la página
    // — el post-pase salta esos párrafos sin pintarles sombreado.
    // Mismo umbral que `fondo_color_pagina` (≥80% en ambas
    // dimensiones): si el relleno es el fondo de la página, la
    // página ya es de ese color y no hay nada que pintar.
    for r in ctx.rellenos {
        let (rx0, ry0, rx1, ry1) =
            crate::reconstruccion_tablas::rect_pintado_relleno(r);
        if rx1 - rx0 >= 0.8 * ctx.ancho_pagina && ry1 - ry0 >= 0.8 * ctx.alto_pagina {
            cajas_tarjeta.push((rx0, ry0, rx1, ry1));
        }
    }
    // (v0.78, R91) Fondos oscuros dibujados (panel/píldora): su
    // texto claro conserva el color (ver el parámetro cajas_fondo).
    cajas_tarjeta.extend_from_slice(ctx.cajas_fondo);
    estado.reporte.texto_claro_oscurecido +=
        oscurecer_texto_claro_sin_fondo(&mut estado.bloques, &cajas_tarjeta);
    // Reglas bajo títulos (v0.37, Planetas): la regla larga justo
    // debajo de un título es su borde inferior (w:pBdr).
    estado.reporte.bordes_titulo +=
        marcar_bordes_titulo(&mut estado.bloques, ctx.lineas, ctx.reglas, ctx.reglas_v, ctx.alto_pagina);
    (estado.bloques, estado.reporte)
}

// (v0.41) Este grupo vive ahora en `crate::reconstruccion_orden`.

// (v0.41) Este grupo vive ahora en `crate::reconstruccion_figuras`.

// (v0.41) Este grupo vive ahora en `crate::reconstruccion_tablas`.

// ---------------------------------------------------------------------------
// Pliegos (v0.32)
// ---------------------------------------------------------------------------

// (v0.41) Este grupo vive ahora en `crate::reconstruccion_paginas`.

/// (v0.42, punto 4) Clave de un medio en `medios_por_objeto`: el
/// objeto del PDF más un hash de sus bytes. Dos apariciones del
/// mismo objeto con los mismos bytes comparten un medio (como
/// antes); el mismo objeto con bytes distintos — p. ej. recortado
/// al CropBox en una página y entero en otra — lleva medios
/// distintos, en vez de que la segunda aparición herede los píxeles
/// recortados de la primera (o al revés).
fn clave_medio(img: &ImagenExtraida) -> (lopdf::ObjectId, u64) {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut h = DefaultHasher::new();
    img.datos.hash(&mut h);
    (img.id_objeto, h.finish())
}

/// (v0.97, R152) Pre-pase de imágenes repetidas iguales (fondo común:
/// membrete o logo de encabezado). Extraído verbatim de `reconstruir`.
fn imagenes_repetidas_iguales(
    paginas: &[crate::pdf_entrada::PaginaExtraida],
) -> HashMap<lopdf::ObjectId, bool> {
// --- Pre-pase: imágenes repetidas iguales ---
// Por cada objeto de imagen, en qué páginas aparece y con qué
// rectángulo. Una imagen repetida igual (mismo objeto, mismo
// rectángulo ±2 pt) en 2+ páginas es un fondo común (membrete o
// logo de encabezado).
let mut repetida_igual: HashMap<lopdf::ObjectId, bool> = HashMap::new();
{
    let mut apariciones: HashMap<lopdf::ObjectId, Vec<(u32, f32, f32, f32, f32)>> =
        HashMap::new();
    for pagina in paginas {
        for img in &pagina.imagenes {
            // (v0.42, punto 4) La identidad se mide con la caja
            // como se pintó: el recorte del ráster al CropBox es
            // distinto en cada página y dos apariciones del mismo
            // objeto dejarían de reconocerse como repetidas.
            let (ix0, iy0, ix1, iy1) = rect_pintado_imagen(img);
            apariciones.entry(img.id_objeto).or_default().push((
                pagina.numero,
                ix0,
                iy0,
                ix1 - ix0,
                iy1 - iy0,
            ));
        }
    }
    for (id, lista) in &apariciones {
        let mut repetida = false;
        for i in 0..lista.len() {
            for j in i + 1..lista.len() {
                let (p0, x0, y0, a0, h0) = lista[i];
                let (p1, x1, y1, a1, h1) = lista[j];
                if p0 != p1
                    && (x0 - x1).abs() <= 2.0
                    && (y0 - y1).abs() <= 2.0
                    && (a0 - a1).abs() <= 2.0
                    && (h0 - h1).abs() <= 2.0
                {
                    repetida = true;
                }
            }
        }
        repetida_igual.insert(*id, repetida);
    }
}

    repetida_igual
}

/// (v0.97, R152) Pre-pase de fondos de cada página: conjunto de
/// fondos por página para cortar sección cuando cambia. Extraído
/// verbatim de `reconstruir`.
fn fondos_de_cada_pagina(
    paginas: &[crate::pdf_entrada::PaginaExtraida],
    es_portada: bool,
    repetida_igual: &HashMap<lopdf::ObjectId, bool>,
) -> Vec<Vec<String>> {
// --- Pre-pase: fondos de cada página ---
// Conjunto de fondos de cada página, en orden, para saber cuándo
// cambia el fondo entre dos páginas consecutivas: ahí se corta
// una sección nueva del .docx. La clasificación es la misma que
// usa el bucle principal. La clave es el objeto de la imagen de
// fondo ("i<num>:<gen>") o el color sólido con su geometría
// ("cRRGGBB@x,y,wxh"); si cambia entre dos páginas, hay sección
// nueva y cada página conserva su fondo.
let fondos_por_pagina: Vec<Vec<String>> = paginas
    .iter()
    .enumerate()
    .map(|(idx, pagina)| {
        let mut claves: Vec<String> = pagina
            .imagenes
            .iter()
            .filter(|img| {
                let repetida = repetida_igual
                    .get(&img.id_objeto)
                    .copied()
                    .unwrap_or(false);
                matches!(
                    clasificar_imagen(
                        img,
                        &pagina.fragmentos,
                        pagina.ancho_efectivo(),
                        pagina.alto_efectivo(),
                        repetida,
                    ),
                    ClaseImagen::Fondo
                )
            })
            .map(|img| format!("i{}:{}", img.id_objeto.0, img.id_objeto.1))
            .collect();
        let tiene_fondo_imagen = !claves.is_empty();
        if let Some(f) =
            fondo_color_pagina(pagina, tiene_fondo_imagen, es_portada && idx == 0)
        {
            claves.push(clave_fondo_color(&f));
        }
        claves.sort();
        claves.dedup();
        claves
    })
    .collect();

    fondos_por_pagina
}

/// (v0.97, R152) Contexto inmutable de la reconstrucción del
/// documento: páginas expandidas, destinos/etiquetas/índice del PDF,
/// configuración y pre-pases (repetidos, imágenes repetidas, fondos).
struct ContextoReconstruccion<'a> {
    paginas: &'a [crate::pdf_entrada::PaginaExtraida],
    destinos_paginas: &'a [u32],
    indice_marcadores: &'a [(String, u32, u32)],
    config: &'a Config,
    repetidos: crate::reconstruccion_encabezado_pie::RepetidosDetectados,
    repetida_igual: HashMap<lopdf::ObjectId, bool>,
    fondos_por_pagina: Vec<Vec<String>>,
    es_portada: bool,
}

/// (v0.97, R152) Estado mutable de la reconstrucción: documento y
/// reporte en curso, muestras compartidas entre páginas, medios ya
/// registrados y memoria entre páginas (fondos de la sección,
/// marcadores emitidos, columnas de la página anterior, arranque
/// forzado previo).
struct EstadoReconstruccion {
    doc: DocumentoSalida,
    reporte: ReporteReconstruccion,
    pie_numeros: Vec<(u32, (String, String, String))>,
    folios_medidos: Vec<(u32, u32)>,
    cierres_pagina: Vec<u32>,
    muestras_interlineado: Vec<(f32, f32)>,
    muestras_paso: Vec<(f32, f32)>,
    muestras_despues: Vec<(f32, f32)>,
    muestras_despues_lista: Vec<(f32, f32)>,
    primera_info: Option<(f32, f32)>,
    listas: EstadoListas,
    medios_por_objeto: HashMap<(lopdf::ObjectId, u64), usize>,
    medios_por_color: HashMap<(u8, u8, u8), usize>,
    siguiente_nota: usize,
    paginas_con_fondo: std::collections::HashSet<u32>,
    fondos_seccion_actual: Option<Vec<usize>>,
    marcadores_emitidos: HashSet<u32>,
    columnas_pagina_previa: Option<(f32, f32, f32)>,
    arranque_forzado_previo: bool,
}

/// (v0.97, R152) Una página del documento: fondos, fragmentos,
/// notas, cuadros, columnas, figuras y post-pases de página, hasta
/// volcar sus bloques en el documento. Extraído verbatim del bucle
/// de páginas de `reconstruir`.
/// (v0.97, R152) Página en curso dentro de `procesar_pagina_documento`:
/// fondos e imágenes clasificados, fragmentos repartidos
/// (pie/cuerpo/girados), notas sin referencia, cuadros de texto,
/// grupos de columnas y bloques de la página ya emitidos.
struct PaginaEnCurso<'a> {
    fondos_pagina_actual: Vec<usize>,
    imagenes_contenido: Vec<&'a ImagenExtraida>,
    imagenes_fondo_pagina: Vec<&'a ImagenExtraida>,
    fragmentos_pagina: Vec<Fragmento>,
    repetido: Vec<bool>,
    pie: Vec<Fragmento>,
    cuerpo: Vec<Fragmento>,
    rotados: Vec<Fragmento>,
    notas_sin_referencia: Vec<(u32, Vec<Corrida>, f32, f32, f32)>,
    dibujos_usados: std::collections::HashSet<usize>,
    cuadros_texto: Vec<(Bloque, f32)>,
    bandas_pagina: Vec<(f32, f32)>,
    grupos: Vec<crate::reconstruccion_orden::GrupoColumna>,
    bloques_pagina: Vec<(Bloque, f32)>,
    imagenes_usadas: HashSet<usize>,
    diapositiva: bool,
    bordes_imagen: Vec<(f32, f32, f32, f32)>,
    cajas_fondo: Vec<(f32, f32, f32, f32)>,
    cajas_tarjeta_pagina: Vec<(f32, f32, f32, f32)>,
}

/// (v0.97, R152) Orden de lectura, clasificación de imágenes (fondo/contenido) y fondo de color sólido de la página.
/// Extraído verbatim de `procesar_pagina_documento`.
fn clasificar_imagenes_pagina<'a>(
    ctx: &ContextoReconstruccion,
    estado: &mut EstadoReconstruccion,
    pag: &mut PaginaEnCurso<'a>,
    indice_pagina: usize,
    pagina: &'a crate::pdf_entrada::PaginaExtraida,
) {
    // Orden de lectura por estructura (v0.14): si al menos la mitad
    // de los fragmentos de texto de la página trae orden del árbol,
    // esta página se lee en orden lógico, no por coordenadas.
    let con_orden = pagina
        .fragmentos
        .iter()
        .filter(|f| f.orden_estructura.is_some())
        .count();
    if con_orden > 0 && con_orden * 2 >= pagina.fragmentos.len() {
        estado.reporte.paginas_orden_estructura += 1;
    }
    // Fondos de esta página (índices en doc.fondos), para fijar
    // los de la sección que empieza aquí.
    pag.fondos_pagina_actual = Vec::new();
    // --- Imágenes: fondo al encabezado, contenido en su lugar ---
    pag.imagenes_contenido = Vec::new();
    // Fondos de una sola página (v0.42, punto 9): van en el
    // cuerpo, anclados detrás del texto (ver abajo, al crear
    // bloques_pagina); no van a imagenes_contenido para no
    // emitirse dos veces (en línea y ancladas).
    pag.imagenes_fondo_pagina = Vec::new();
    for img in &pagina.imagenes {
        let repetida = ctx.repetida_igual
            .get(&img.id_objeto)
            .copied()
            .unwrap_or(false);
        match clasificar_imagen(
            img,
            &pagina.fragmentos,
            pagina.ancho_efectivo(),
            pagina.alto_efectivo(),
            repetida,
        ) {
            ClaseImagen::EnLinea => pag.imagenes_contenido.push(img),
            ClaseImagen::FondoPagina => pag.imagenes_fondo_pagina.push(img),
            ClaseImagen::Dudosa => {
                estado.reporte.imagenes_dudosas += 1;
                estado.reporte.avisos.push(format!(
                    "Página {}: la imagen {} cubre casi toda la página pero tapa texto (se dibujó encima de él); no se pudo clasificar como fondo y se dejó en línea.",
                    pagina.numero, img.nombre
                ));
                pag.imagenes_contenido.push(img);
            }
            ClaseImagen::Fondo => {
                if estado.paginas_con_fondo.insert(pagina.numero) {
                    estado.reporte.paginas_fondo += 1;
                }
                // Cada fondo distinto se registra una sola vez (por
                // objeto) y se anota en los fondos de esta página:
                // un PDF con fondo distinto por página conserva
                // cada fondo en su página (las secciones se cortan
                // donde cambia el conjunto de fondos).
                //
                // (v0.46) Un fondo es (medio, geometría), no solo
                // medio: la misma imagen repetida puede cambiar
                // de sitio o de tamaño entre páginas (el QR de la
                // boleta: 43,8 pt a 455,7 pt en las pp. 1-6 y
                // 56,7 pt a 666 pt en las 7-12) y la geometría de
                // su primera aparición no vale para las demás: el
                // encabezado de la segunda sección lo dibujaba
                // ~210 pt demasiado arriba y más pequeño. El medio
                // (los bytes) se sigue compartiendo: una sola
                // imagen en word/media, dos fondos que apuntan a
                // ella, cada uno con su geometría medida. El
                // cambio de fondo corta la sección como antes, así
                // que cada sección lleva su propio encabezado con
                // su geometría.
                let idx_medio = match estado.medios_por_objeto.get(&clave_medio(img)) {
                    Some(&i) => i,
                    None => {
                        let idx = estado.doc.medios.len();
                        estado.doc.medios.push(Medio {
                            datos: img.datos.clone(),
                            formato: img.formato,
                        });
                        estado.medios_por_objeto.insert(clave_medio(img), idx);
                        idx
                    }
                };
                let misma_geometria = |f: &Fondo| {
                    f.medio == idx_medio
                        && (f.x_pt - img.x).abs() <= 1.0
                        && (f.y_pt - img.y).abs() <= 1.0
                        && (f.ancho_pt - img.ancho_pt).abs() <= 1.0
                        && (f.alto_pt - img.alto_pt).abs() <= 1.0
                };
                let idx_fondo = match estado.doc.fondos.iter().position(misma_geometria) {
                    Some(i) => i,
                    None => {
                        let i = estado.doc.fondos.len();
                        estado.doc.fondos.push(Fondo {
                            medio: idx_medio,
                            x_pt: img.x,
                            y_pt: img.y,
                            ancho_pt: img.ancho_pt,
                            alto_pt: img.alto_pt,
                            // (v0.45, WC) El borde inferior
                            // pintado (no la altura declarada)
                            // manda en el margen superior.
                            pintado: crate::reconstruccion_tablas::rect_pintado_imagen(
                                img,
                            ),
                        });
                        if estado.doc.fondo_tamano_pagina.is_none() {
                            estado.doc.fondo_tamano_pagina = Some((
                                pagina.ancho_efectivo(),
                                pagina.alto_efectivo(),
                            ));
                        }
                        estado.reporte.imagenes_membrete += 1;
                        estado.reporte.imagenes_fondo += 1;
                        i
                    }
                };
                if !pag.fondos_pagina_actual.contains(&idx_fondo) {
                    pag.fondos_pagina_actual.push(idx_fondo);
                }
            }
        }
    }
    // --- Fondo de color sólido de la página ---
    // Un rectángulo de color que cubre la página se escribe como
    // imagen de fondo (PNG 1×1 de ese color, estirado a la página
    // por el anclado del encabezado), por el mismo camino que las
    // imágenes de fondo: detrás del texto y con sección propia
    // cuando el color cambia. Las demás imágenes van encima (en
    // línea, como hasta ahora) y el texto encima de todo.
    if let Some(((r, g, b), x0, y0, w, h)) = fondo_color_pagina(
        pagina,
        !pag.fondos_pagina_actual.is_empty(),
        ctx.es_portada && indice_pagina == 0,
    ) {
        let idx_medio = match estado.medios_por_color.get(&(r, g, b)) {
            Some(&i) => i,
            None => {
                let i = estado.doc.medios.len();
                estado.doc.medios.push(Medio {
                    datos: png_color_solido((r, g, b)),
                    formato: crate::pdf_entrada::FormatoImagen::Png,
                });
                estado.medios_por_color.insert((r, g, b), i);
                i
            }
        };
        let idx_fondo = match estado.doc.fondos.iter().position(|f| {
            f.medio == idx_medio
                && (f.x_pt - x0).abs() <= 1.0
                && (f.y_pt - y0).abs() <= 1.0
                && (f.ancho_pt - w).abs() <= 1.0
                && (f.alto_pt - h).abs() <= 1.0
        }) {
            Some(i) => i,
            None => {
                let i = estado.doc.fondos.len();
                estado.doc.fondos.push(Fondo {
                    medio: idx_medio,
                    x_pt: x0,
                    y_pt: y0,
                    ancho_pt: w,
                    alto_pt: h,
                    // Un fondo de color sólido se pinta entero:
                    // su rectángulo pintado es su propia caja.
                    pintado: (x0, y0, x0 + w, y0 + h),
                });
                if estado.doc.fondo_tamano_pagina.is_none() {
                    estado.doc.fondo_tamano_pagina = Some((
                        pagina.ancho_efectivo(),
                        pagina.alto_efectivo(),
                    ));
                }
                estado.reporte.imagenes_fondo += 1;
                i
            }
        };
        if !pag.fondos_pagina_actual.contains(&idx_fondo) {
            pag.fondos_pagina_actual.push(idx_fondo);
        }
        if estado.paginas_con_fondo.insert(pagina.numero) {
            estado.reporte.paginas_fondo += 1;
        }
        estado.reporte.paginas_fondo_color += 1;
        estado.reporte
            .colores_fondo
            .push(format!("{:02X}{:02X}{:02X}", r, g, b));
    }
    for f in &pagina.imagenes_fallidas {
        estado.reporte
            .imagenes_fallidas
            .push(format!("Página {}: {}", pagina.numero, f));
    }
    }

/// (v0.97, R152) Fragmentos de la página: resaltados, repetidos, slug, folio y reparto en pie/cuerpo/girados.
/// Extraído verbatim de `procesar_pagina_documento`.
fn repartir_fragmentos_pagina<'a>(
    ctx: &ContextoReconstruccion,
    estado: &mut EstadoReconstruccion,
    pag: &mut PaginaEnCurso<'a>,
    indice_pagina: usize,
    pagina: &'a crate::pdf_entrada::PaginaExtraida,
) {
    // --- Fragmentos: pie, girados, cuerpo ---
    // Antes de repartirlos se marca el subrayado/tachado de cada
    // uno con las líneas finas dibujadas de la página.
    pag.fragmentos_pagina = pagina.fragmentos.clone();
    marcar_subrayados(&mut pag.fragmentos_pagina, &pagina.lineas_finas);
    // Resaltados de anotaciones /Highlight (v0.11): se marcan los
    // fragmentos cubiertos por cada quad, con el color de /C.
    for anot in pagina
        .anotaciones
        .iter()
        .filter(|a| a.tipo == TipoAnotacion::Resaltado)
    {
        if anot.quads.is_empty() {
            estado.reporte.anotaciones_sin_equivalente += 1;
            estado.reporte.avisos.push(format!(
                "Página {}: un resaltado sin QuadPoints no se pudo convertir.",
                pagina.numero
            ));
            continue;
        }
        let color = anot
            .color
            .map(color_resaltado)
            .unwrap_or("yellow")
            .to_string();
        let quads: Vec<(f32, f32, f32, f32, String)> = anot
            .quads
            .iter()
            .map(|q| {
                (
                    q.0,
                    pagina.alto_efectivo() - q.3,
                    q.2,
                    pagina.alto_efectivo() - q.1,
                    color.clone(),
                )
            })
            .collect();
        if marcar_resaltados(&mut pag.fragmentos_pagina, &quads) > 0 {
            estado.reporte.resaltados += 1;
        } else {
            estado.reporte.avisos.push(format!(
                "Página {}: un resaltado no cubre ningún texto y no se convirtió.",
                pagina.numero
            ));
        }
    }
    // Anotaciones sin equivalente en Word (v0.11): solo se avisan.
    for anot in pagina.anotaciones.iter() {
        if let TipoAnotacion::Otro(sub) = &anot.tipo {
            estado.reporte.anotaciones_sin_equivalente += 1;
            estado.reporte.avisos.push(format!(
                "Página {}: anotación {} sin equivalente en Word; no se convirtió.",
                pagina.numero, sub
            ));
        }
    }
    // (v0.56, P0) Fragmentos del encabezado/pie repetido de esta
    // página: ya viven en la parte header/footer del Word (ver el
    // pre-pase `detectar_repetidos`); no entran al cuerpo, no son
    // folio y no alimentan `pie_numero`. Tiene prioridad sobre
    // `solo_numero`: el número de un pie repetido es campo PAGE,
    // no folio suelto.
    pag.repetido = crate::reconstruccion_encabezado_pie::marcar_repetidos(
        &pag.fragmentos_pagina,
        pagina,
        &ctx.repetidos,
    );
    // (v0.42, punto 2) Marcas de producción (slug de
    // maquetación): una línea que combina fecha + hora +
    // «Página N» es marca, no contenido (ver
    // es_marca_produccion). Se calcula antes que solo_numero:
    // el «Página» del slug no es un folio (no alimenta el
    // campo PAGE del pie) y ninguno de sus fragmentos llega
    // al cuerpo.
    let es_slug: Vec<bool> = pag.fragmentos_pagina
        .iter()
        .enumerate()
        // (v0.87, R135) Lo declarado encabezado/pie por el
        // productor no es marca de producción: es contenido.
        .map(|(i, f)| {
            f.artefacto.is_none() && es_marca_produccion(&pag.fragmentos_pagina, i)
        })
        .collect();
    // Un fragmento que es solo un número ("1") o "Página N", está solo
    // en su línea base y está en la zona de pie (<55 pt del borde
    // inferior) o de encabezado (<60 pt del borde superior) es un
    // número de página: se descarta. Un dígito solo en el cuerpo es
    // una referencia de nota al pie (superíndice) y se conserva.
    // (v0.31) También es folio el número solo que es el texto más
    // bajo de la página y va separado del cuerpo (ver
    // es_folio_pagina): el folio de un PDF cuya caja visible es
    // menor que el MediaBox queda fuera de la zona de pie.
    let solo_numero: Vec<bool> = pag.fragmentos_pagina
        .iter()
        .enumerate()
        .map(|(i, f)| {
            // (v0.42, punto 2) La marca de producción no es folio:
            // su «Página N» no alimenta el campo PAGE del pie.
            if es_slug[i] {
                return false;
            }
            // (v0.56, P0) El número de un pie repetido no es
            // folio suelto: ya es campo PAGE en la parte footer.
            if pag.repetido[i] {
                return false;
            }
            // (v0.87, R135) Un número dentro de un encabezado/pie
            // declarado es parte de ese bloque, no folio suelto
            // que se descarta en silencio.
            if f.artefacto.is_some() {
                return false;
            }
            let t = f.texto.trim();
            let es_numero = (!t.is_empty() && t.chars().all(|c| c.is_ascii_digit()))
                || t.starts_with("Página");
            if !es_numero {
                return false;
            }
            if f.y < 60.0
                || f.y > pagina.alto_efectivo() - 55.0
                || es_folio_pagina(&pag.fragmentos_pagina, i)
            {
                !pag.fragmentos_pagina
                    .iter()
                    .enumerate()
                    .any(|(j, o)| j != i && (o.y - f.y).abs() <= 2.5)
            } else {
                false
            }
        })
        .collect();
    // Número de página del pie (v0.11): un fragmento solo-número
    // en la zona del pie es el número de página del documento, no
    // texto. Se guarda su patrón (prefijo/sufijo/alineación) para
    // escribirlo como campo PAGE en el pie de Word, no como texto
    // fijo.
    for (i, es_num) in solo_numero.iter().enumerate() {
        if !*es_num {
            continue;
        }
        let f = &pag.fragmentos_pagina[i];
        // Encabezado, no pie: un número solo en la zona superior es
        // el número de página del encabezado, no el del pie. (v0.31)
        // El folio detectado por es_folio_pagina es pie aunque su y
        // no llegue a la zona de 55 pt del borde inferior.
        if f.y <= pagina.alto_efectivo() - 55.0 && !es_folio_pagina(&pag.fragmentos_pagina, i) {
            continue;
        }
        let t = f.texto.trim();
        let (prefijo, sufijo) = if let Some(resto) = t.strip_prefix("Página") {
            let resto = resto.trim();
            let n_digitos = resto.chars().take_while(|c| c.is_ascii_digit()).count();
            if n_digitos == 0 {
                continue;
            }
            ("Página ".to_string(), resto[n_digitos..].trim().to_string())
        } else if t.chars().all(|c| c.is_ascii_digit()) {
            (String::new(), String::new())
        } else {
            continue;
        };
        let centro = f.x + f.ancho / 2.0;
        let ancho_pag = pagina.ancho_efectivo();
        let alineacion = if centro < 0.4 * ancho_pag {
            "left"
        } else if centro > 0.6 * ancho_pag {
            "right"
        } else {
            "center"
        };
        // (v0.42) El valor numérico es el folio impreso de esta
        // página del PDF: se guarda para el pgNumType (el campo
        // PAGE debe mostrar el folio del libro, no el nº de página
        // del PDF). "Página N" aporta N; un número solo aporta él.
        let valor_folio: Option<u32> = if let Some(resto) = t.strip_prefix("Página") {
            resto
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse()
                .ok()
        } else if t.chars().all(|c| c.is_ascii_digit()) {
            t.parse().ok()
        } else {
            None
        };
        if let Some(v) = valor_folio {
            estado.folios_medidos.push(((indice_pagina + 1) as u32, v));
        }
        // (v0.31) Se guarda con el número de página del PDF (1-based)
        // para detectar si el folio alterna de lado por paridad.
        estado.pie_numeros.push((
            (indice_pagina + 1) as u32,
            (prefijo, sufijo, alineacion.to_string()),
        ));
    }
    pag.pie = Vec::new();
    pag.cuerpo = Vec::new();
    pag.rotados = Vec::new();
    for (i, frag) in pag.fragmentos_pagina.iter().enumerate() {
        if solo_numero[i] || es_slug[i] || pag.repetido[i] {
            continue;
        }
        // Pie de página en espacio de visualización: en una página
        // girada se comprueba antes que el ángulo, porque todo su
        // texto trae ángulo de /Rotate y si no el pie caería en
        // "rotados" y aparecería en el cuerpo.
        let en_pie = frag.y > pagina.alto_efectivo() - 55.0;
        // (v0.87, R135) Encabezado/pie declarado que no se
        // levantó a la parte header/footer (una sola página,
        // texto que cambia): se conserva en el cuerpo en su
        // posición, no cae en el saco de notas al pie.
        if frag.artefacto.is_some() && frag.angulo.abs() <= 1.0 {
            pag.cuerpo.push(frag.clone());
        } else if pagina.rotacion != 0 && en_pie {
            pag.pie.push(frag.clone());
        } else if frag.angulo.abs() > 1.0 {
            pag.rotados.push(frag.clone());
        } else if en_pie {
            pag.pie.push(frag.clone());
        } else {
            pag.cuerpo.push(frag.clone());
        }
    }
    // Notas al pie que suben más de 55 pt (varias notas): si hay un
    // hueco grande (>50 pt) y lo que sigue es texto pequeño en los
    // últimos 200 pt de la página, son notas, no cuerpo. El texto
    // tiene que ser claramente más pequeño que el cuerpo (una nota
    // real va en cuerpo menor): sin eso, un bloque de firmas con
    // espacio para firmar (hueco de 66 pt y nombres a 11 pt, tamaño
    // de cuerpo) se confundía con notas al pie y se sacaba de la
    // tabla de firmas.
    if !pag.cuerpo.is_empty() {
        let mut tams_cuerpo: Vec<f32> = pag.cuerpo.iter().map(|f| f.tamano).collect();
        tams_cuerpo.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let tam_mediano = tams_cuerpo
            .get(tams_cuerpo.len() / 2)
            .copied()
            .unwrap_or(11.0);
        let mut bases: Vec<f32> = pag.cuerpo.iter().map(|f| f.y).collect();
        bases.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut bases_dedup: Vec<f32> = Vec::new();
        for y in bases {
            if bases_dedup
                .last()
                .map(|p| (y - *p).abs() > 2.5)
                .unwrap_or(true)
            {
                bases_dedup.push(y);
            }
        }
        let mut umbral: Option<f32> = None;
        for w in bases_dedup.windows(2) {
            if w[1] - w[0] > 50.0 && w[1] > pagina.alto_efectivo() - 200.0 {
                let abajo: Vec<&Fragmento> =
                    pag.cuerpo.iter().filter(|f| f.y >= w[1] - 2.5).collect();
                if !abajo.is_empty()
                    && abajo
                        .iter()
                        .all(|f| f.tamano <= 11.5 && f.tamano <= 0.9 * tam_mediano)
                {
                    umbral = Some(w[1] - 2.5);
                }
            }
        }
        if let Some(u) = umbral {
            let mut resto: Vec<Fragmento> = Vec::new();
            for frag in pag.cuerpo.drain(..) {
                if frag.y >= u && frag.angulo == 0.0 {
                    pag.pie.push(frag);
                } else {
                    resto.push(frag);
                }
            }
            pag.cuerpo = resto;
        }
    }
    if !pag.rotados.is_empty() {
        estado.reporte.texto_rotado += 1;
        if pagina.rotacion != 0 {
            // Página girada (v0.18): el orden ya es el de la
            // página tal como se ve, no aproximado.
            estado.reporte.avisos.push(format!(
                "Página {}: hay texto girado (página /Rotate {}); se extrajo en el orden de lectura de la página tal como se ve.",
                pagina.numero, pagina.rotacion
            ));
        } else {
            estado.reporte.avisos.push(format!(
                "Página {}: hay texto girado; se extrajo en orden de lectura aproximado.",
                pagina.numero
            ));
        }
    }
    }

/// (v0.97, R152) Notas al pie de la página y su enlace con las referencias del cuerpo.
/// Extraído verbatim de `procesar_pagina_documento`.
fn notas_al_pie_pagina<'a>(
    ctx: &ContextoReconstruccion,
    estado: &mut EstadoReconstruccion,
    pag: &mut PaginaEnCurso<'a>,
    _indice_pagina: usize,
    pagina: &'a crate::pdf_entrada::PaginaExtraida,
) {
    // --- Notas al pie ---
    let notas_pie = procesar_pie(&pag.pie, pagina.alto_efectivo(), ctx.config);
    let mut mapa_notas: HashMap<u32, usize> = HashMap::new();
    pag.notas_sin_referencia =
        Vec::new();
    if !notas_pie.is_empty() {
        // Tamaño mediano del cuerpo para detectar referencias (superíndices).
        let mut tams: Vec<f32> = pag.cuerpo.iter().map(|f| f.tamano).collect();
        tams.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let tam_mediano = tams.get(tams.len() / 2).copied().unwrap_or(11.0);
        // Índices de fragmentos candidatos a referencia: dígitos pequeños.
        let mut candidatos: Vec<usize> = Vec::new();
        for (i, frag) in pag.cuerpo.iter().enumerate() {
            let t = frag.texto.trim();
            if frag.tamano > 0.7 * tam_mediano
                || t.is_empty()
                || !t.chars().all(|c| c.is_ascii_digit())
                || t.len() > 3
            {
                continue;
            }
            let numero: u32 = match t.parse() {
                Ok(n) => n,
                Err(_) => continue,
            };
            if notas_pie.iter().any(|(n, _, _, _, _)| *n == numero) {
                candidatos.push(i);
            }
        }
        for i in candidatos {
            let (y_ref, tam_ref, numero) = {
                let frag = &pag.cuerpo[i];
                (
                    frag.y,
                    frag.tamano,
                    frag.texto.trim().parse::<u32>().unwrap_or(0),
                )
            };
            // ¿Está elevado sobre una línea cercana? (superíndice).
            let mut mejor: Option<f32> = None;
            for (j, otro) in pag.cuerpo.iter().enumerate() {
                if j == i || otro.nota_pie.is_some() {
                    continue;
                }
                let d = otro.y - y_ref;
                if d >= 1.0 && d <= 8.0 && (otro.tamano - tam_ref).abs() > 2.0 {
                    if mejor.map(|m| d < m).unwrap_or(true) {
                        mejor = Some(otro.y);
                    }
                }
            }
            if let Some(y_linea) = mejor {
                // Una misma nota puede referenciarse varias veces: un solo id.
                let id = match mapa_notas.get(&numero) {
                    Some(&id) => id,
                    None => {
                        let id = estado.siguiente_nota;
                        estado.siguiente_nota += 1;
                        mapa_notas.insert(numero, id);
                        id
                    }
                };
                pag.cuerpo[i].y = y_linea;
                pag.cuerpo[i].nota_pie = Some(id);
            }
        }
        // Referencias sin nota (la nota no se detectó o está en otra
        // página): no se dejan como párrafo suelto; se pegan a su
        // línea para que queden como texto en línea (superíndice).
        let mut a_pegar: Vec<(usize, f32)> = Vec::new();
        for (i, frag) in pag.cuerpo.iter().enumerate() {
            if frag.nota_pie.is_some() {
                continue;
            }
            let t = frag.texto.trim();
            if frag.tamano > 0.7 * tam_mediano
                || t.is_empty()
                || !t.chars().all(|c| c.is_ascii_digit())
                || t.len() > 3
            {
                continue;
            }
            let (y_ref, tam_ref) = (frag.y, frag.tamano);
            let mut mejor: Option<f32> = None;
            for (j, otro) in pag.cuerpo.iter().enumerate() {
                if j == i || otro.nota_pie.is_some() {
                    continue;
                }
                let d = otro.y - y_ref;
                if d >= 1.0 && d <= 8.0 && (otro.tamano - tam_ref).abs() > 2.0 {
                    if mejor.map(|m| d < m).unwrap_or(true) {
                        mejor = Some(otro.y);
                    }
                }
            }
            if let Some(y_linea) = mejor {
                a_pegar.push((i, y_linea));
            }
        }
        for (i, y_linea) in a_pegar {
            pag.cuerpo[i].y = y_linea;
        }
        // Reparte las notas: con referencia -> notas reales; sin ella ->
        // párrafos al final de la página.
        for (numero, corridas, x0, x1, y) in notas_pie {
            match mapa_notas.get(&numero) {
                Some(&id) => {
                    while estado.doc.notas_pie.len() + 2 < id {
                        estado.doc.notas_pie.push(Vec::new());
                    }
                    let pos = id - 2;
                    if estado.doc.notas_pie.len() == pos {
                        estado.doc.notas_pie.push(corridas);
                    } else if estado.doc.notas_pie.len() > pos {
                        estado.doc.notas_pie[pos] = corridas;
                    }
                }
                None => pag.notas_sin_referencia.push((numero, corridas, x0, x1, y)),
            }
        }
        if !pag.notas_sin_referencia.is_empty() {
            estado.reporte.avisos.push(format!(
                "Página {}: {} nota(s) al pie sin referencia en el texto; se anclaron en su posición medida junto a su bloque.",
                pagina.numero,
                pag.notas_sin_referencia.len()
            ));
        }
    }
    }

/// (v0.97, R152) Viñetas dibujadas y cuadros de texto encerrados por rectángulo o relleno.
/// Extraído verbatim de `procesar_pagina_documento`.
fn cuadros_texto_pagina<'a>(
    ctx: &ContextoReconstruccion,
    estado: &mut EstadoReconstruccion,
    pag: &mut PaginaEnCurso<'a>,
    _indice_pagina: usize,
    pagina: &'a crate::pdf_entrada::PaginaExtraida,
) {
    // --- Cuadros de texto (v0.11) ---
    // Detecta el texto encerrado por un rectángulo dibujado o por
    // un relleno de color y lo saca del cuerpo antes de dividir en
    // columnas, para que no se mezcle con los párrafos normales.
    // Dibujos de vectores ya emitidos en esta página (v0.9).
    pag.dibujos_usados =
        std::collections::HashSet::new();
    // (v0.78, R92) Viñetas dibujadas: qué pasa — algunos
    // exportadores (Chromium/Skia) pintan el marcador de lista
    // como un círculo relleno de ~4 pt, sin glifo de texto; sin
    // marcador, los ítems se fundían en un solo párrafo y los
    // círculos salían como formas sueltas. Por qué la guarda es
    // general: un marcador es una forma pequeña rellena, del
    // color del texto, a la izquierda del inicio de un renglón
    // y a la altura de su base, repetida en la misma x con el
    // texto empezando en la misma x en al menos dos renglones
    // (una lista); un punto decorativo suelto no se repite así.
    // Se inyecta un fragmento «•» en la posición del dibujo y
    // el dibujo se marca usado: el camino de listas de siempre
    // hace el resto (ítems separados con numPr de viñeta).
    {
        // Candidatos: (índice dibujo, x marcador, x texto, y base, tamaño, color texto)
        let mut candidatos: Vec<(usize, f32, f32, f32, f32)> = Vec::new();
        for (idx, d) in pagina.dibujos.iter().enumerate() {
            if !d.con_relleno
                || !(2.0..=7.0).contains(&d.ancho_pt)
                || !(2.0..=7.0).contains(&d.alto_pt)
                || d.ancho_pt / d.alto_pt < 0.6
                || d.ancho_pt / d.alto_pt > 1.6
            {
                continue;
            }
            let centro_y = d.y + d.alto_pt / 2.0;
            // Renglón cuyo inicio cae a la derecha del marcador.
            let mut mejor: Option<&crate::pdf_entrada::Fragmento> = None;
            for f in pag.cuerpo.iter() {
                let hueco = f.x - (d.x + d.ancho_pt);
                if !(2.0..=30.0).contains(&hueco) {
                    continue;
                }
                let dy = f.y - centro_y;
                if dy < 0.05 * f.tamano || dy > 0.65 * f.tamano {
                    continue;
                }
                // Es el inicio de su renglón: nada a su izquierda
                // en la misma base.
                let hay_izquierda = pag.cuerpo.iter().any(|o| {
                    (o.y - f.y).abs() <= 2.0 && o.x < f.x - 2.0 && o.x > d.x - 2.0
                });
                if hay_izquierda {
                    continue;
                }
                // Color del marcador cercano al del texto.
                if let (Some(cr), Some(ct)) = (d.color_relleno, f.color) {
                    let dist = (cr.0 as i32 - ct.0 as i32).abs()
                        + (cr.1 as i32 - ct.1 as i32).abs()
                        + (cr.2 as i32 - ct.2 as i32).abs();
                    if dist > 90 {
                        continue;
                    }
                }
                if mejor.map_or(true, |m| f.x < m.x) {
                    mejor = Some(f);
                }
            }
            if let Some(f) = mejor {
                candidatos.push((idx, d.x, f.x, f.y, f.tamano));
            }
        }
        // Solo grupos repetidos: misma x de marcador y de texto.
        let mut inyectar: Vec<(usize, f32, f32, f32)> = Vec::new();
        for c in &candidatos {
            let grupo = candidatos
                .iter()
                .filter(|o| (o.1 - c.1).abs() <= 2.0 && (o.2 - c.2).abs() <= 3.0)
                .count();
            if grupo >= 2 {
                inyectar.push((c.0, c.1, c.3, c.4));
            }
        }
        for (idx, x_marcador, y_base, tamano) in inyectar {
            let d = &pagina.dibujos[idx];
            let mut frag = pag.cuerpo
                .iter()
                .find(|f| (f.y - y_base).abs() <= 0.5 && f.x > x_marcador)
                .cloned()
                .unwrap_or_else(|| crate::pdf_entrada::Fragmento {
                    texto: String::new(),
                    x: x_marcador,
                    y: y_base,
                    ancho: d.ancho_pt,
                    tamano,
                    negrita: false,
                    cursiva: false,
                    fuente: String::new(),
                    color: d.color_relleno,
                    enlace: None,
                    enlace_interno: None,
                    nota_pie: None,
                    campo_formulario: None,
                    lang: None,
                    orden_estructura: None,
                    rol_estructura: None,
                    desplazamiento: 0.0,
                    subrayado: false,
                    tachado: false,
                    resaltado: None,
                    de_ocr: false,
                    artefacto: None,
                    glifos_x: Vec::new(),
                    angulo: 0.0,
                    vertical: false,
                    orden: 0,
                    mcid: None,
                });
            // (v0.94, R149) El marcador dibujado conserva su
            // forma: cuadrado relleno es «▪», círculo «•».
            frag.texto = if d.forma
                == Some(crate::pdf_entrada::FormaNativa::Rectangulo)
            {
                "▪".to_string()
            } else {
                "•".to_string()
            };
            frag.x = x_marcador;
            frag.y = y_base;
            frag.ancho = d.ancho_pt;
            frag.tamano = tamano;
            frag.enlace = None;
            frag.enlace_interno = None;
            frag.nota_pie = None;
            pag.cuerpo.push(frag);
            pag.dibujos_usados.insert(idx);
            estado.reporte.vinetas_dibujadas += 1;
        }
    }
    pag.cuadros_texto = detectar_cuadros_texto(
        &mut pag.cuerpo,
        pagina,
        &mut pag.dibujos_usados,
        &mut estado.listas,
        &mut estado.muestras_paso,
        &mut estado.muestras_despues,
        &mut estado.muestras_despues_lista,
        &mut estado.reporte,
        ctx.config,
    );
    }

/// (v0.97, R152) Bandas y grupos de columnas, fondos de una página y reconstrucción de cada grupo.
/// Extraído verbatim de `procesar_pagina_documento`.
fn grupos_columnas_pagina<'a>(
    ctx: &ContextoReconstruccion,
    estado: &mut EstadoReconstruccion,
    pag: &mut PaginaEnCurso<'a>,
    _indice_pagina: usize,
    pagina: &'a crate::pdf_entrada::PaginaExtraida,
) {
    // --- Columnas y reconstrucción del cuerpo ---
    // (v0.82, R112) Bandas del cuerpo a nivel página, antes de
    // partir en grupos: un grupo puede traer una sola columna
    // (la otra escalonada tras una figura) y aun así la región
    // se rescata contra las bandas de la página entera.
    pag.bandas_pagina = if es_diapositiva(pagina) || pagina.es_panel_impuesto {
        Vec::new()
    } else {
        let lineas_pagina = agrupar_lineas(&pag.cuerpo, pagina.alto_efectivo());
        bandas_columnas_pagina(&lineas_pagina, pagina.ancho_efectivo(), ctx.config)
    };
    if std::env::var_os("NWISH_DEBUG_REGION").is_some() && !pag.bandas_pagina.is_empty() {
        eprintln!("[region] bandas_pagina p{}: {:?}", pagina.numero, pag.bandas_pagina);
    }
    pag.grupos = dividir_columnas(&pag.cuerpo, pagina.ancho_efectivo());
    if pag.grupos.len() > 1 {
        estado.reporte.columnas += 1;
        estado.reporte.avisos.push(format!(
            "Página {}: texto en {} columnas; se reconstruyó columna por columna.",
            pagina.numero,
            pag.grupos.len()
        ));
    }
    pag.bloques_pagina = Vec::new();
    // Fondos de una sola página (v0.42, punto 9): imágenes a
    // sangre con texto encima que no se repiten — van en el
    // cuerpo, ancladas detrás del texto en su posición y tamaño
    // medidos, no al encabezado. Se emiten antes que el resto de
    // la página: su anclaje es absoluto de página, así que el
    // párrafo portador solo decide en qué página sale (esta
    // misma, junto a su texto), y al ir primeras quedan en la
    // página del panel aunque el texto fluya. No llevan pie
    // (keep_next=false): no son figuras con leyenda.
    for img in &pag.imagenes_fondo_pagina {
        let idx = if let Some(i) = estado.medios_por_objeto.get(&clave_medio(img)) {
            *i
        } else {
            let i = estado.doc.medios.len();
            estado.doc.medios.push(Medio {
                datos: img.datos.clone(),
                formato: img.formato,
            });
            estado.medios_por_objeto.insert(clave_medio(img), i);
            i
        };
        estado.reporte.imagenes += 1;
        estado.reporte.imagenes_fondo_pagina += 1;
        pag.bloques_pagina.push((
            Bloque::ImagenAnclada {
                medio: idx,
                x_pt: img.x,
                y_pt: img.y,
                ancho_pt: img.ancho_pt,
                alto_pt: img.alto_pt,
                descripcion: img.descripcion.clone(),
                detras: true,
                ancla_parrafo: false,
                keep_next: false,
            },
            img.y,
        ));
    }
    // Imágenes de contenido ya asignadas a un grupo de columnas
    // (por índice en `imagenes_contenido`, v0.16): las que no
    // caigan en ningún grupo se emiten después como bloque propio
    // (figuras de ancho completo entre columnas).
    pag.imagenes_usadas = HashSet::new();
    // Diapositiva o no (v0.8): decide si los dibujos de vectores van
    // anclados en su posición absoluta o en línea. (v0.33) Las
    // mitades de una imposición partida son contenido posicional
    // como una diapositiva (una portada: foto, bandas y texto en
    // su sitio): sus dibujos van anclados y no se detectan tablas.
    pag.diapositiva = es_diapositiva(pagina) || pagina.es_panel_impuesto;
    // Rectángulos de las imágenes de la página (v0.18):
    // (x0, x1, y0, y1) para la alineación derecha de párrafos (p.
    // ej. el autor bajo la foto de portada). Sin las imágenes que
    // cubren casi toda la página (fondos): su borde derecho es el
    // de la página y alinearía a la derecha cualquier línea corta
    // que terminara cerca del margen derecho. Se calcula una vez
    // por página: lo usan los grupos y las notas al pie sin
    // referencia.
    let ancho_pag = pagina.ancho_efectivo();
    pag.bordes_imagen = pagina
        .imagenes
        .iter()
        .filter(|img| img.ancho_pt < 0.9 * ancho_pag)
        .map(|img| (img.x, img.x + img.ancho_pt, img.y, img.y + img.alto_pt))
        .collect();
    // (v0.78, R91) Cajas de fondo oscuro dibujado: dibujos con
    // relleno oscuro (luminancia < 0,65) de tamaño de panel o
    // píldora y rellenos oscuros equivalentes. El texto claro
    // sobre ellos conserva su color (ver reconstruir_pagina).
    let es_oscuro = |c: (u8, u8, u8)| {
        (0.299 * c.0 as f32 + 0.587 * c.1 as f32 + 0.114 * c.2 as f32) < 0.65 * 255.0
    };
    pag.cajas_fondo = pagina
        .dibujos
        .iter()
        .filter(|d| {
            d.con_relleno
                && d.color_relleno.map_or(false, es_oscuro)
                && d.ancho_pt >= 20.0
                && d.alto_pt >= 12.0
                && d.forma != Some(crate::pdf_entrada::FormaNativa::Linea)
        })
        .map(|d| (d.x, d.y, d.x + d.ancho_pt, d.y + d.alto_pt))
        .collect();
    pag.cajas_fondo.extend(
        pagina
            .rellenos
            .iter()
            .filter(|r| es_oscuro(r.color))
            .map(|r| crate::reconstruccion_tablas::rect_pintado_relleno(r)),
    );
    for grupo in &pag.grupos {
        let lineas = agrupar_lineas(&grupo.fragmentos, pagina.alto_efectivo());
        if lineas.is_empty() {
            continue;
        }
        let (bloques, rep_pagina) =
            reconstruir_pagina(&lineas, pagina.ancho_efectivo(), pagina.alto_efectivo(), &pagina.reglas_horizontales, &pagina.reglas_verticales, &pagina.rellenos, &pagina.degradados, &pag.bordes_imagen, estado.doc.margenes, &mut estado.listas, &mut estado.muestras_interlineado, &mut estado.muestras_paso, &mut estado.muestras_despues, &mut estado.muestras_despues_lista, &mut estado.primera_info, pag.diapositiva, ctx.config, &pag.cajas_fondo, &pag.bandas_pagina);
        estado.reporte.tablas += rep_pagina.tablas;
        estado.reporte.filas_tabla += rep_pagina.filas_tabla;
        estado.reporte.regiones_degradadas += rep_pagina.regiones_degradadas;
        estado.reporte.columnas_texto += rep_pagina.columnas_texto;
        estado.reporte.bordes_titulo += rep_pagina.bordes_titulo;
        estado.reporte.texto_claro_oscurecido += rep_pagina.texto_claro_oscurecido;
        estado.reporte.degradados += pagina.degradados.len();
        // Intercala las imágenes de este grupo por su y, en
        // bandas horizontales (ver `bandas_imagenes`). Una imagen
        // ya asignada a un grupo anterior no se vuelve a emitir
        // (su centro puede caer justo en el borde compartido).
        let mut imgs: Vec<&ImagenExtraida> = pag.imagenes_contenido
            .iter()
            .enumerate()
            .filter(|(idx, img)| {
                if pag.imagenes_usadas.contains(idx) {
                    return false;
                }
                let cx = img.x + img.ancho_pt / 2.0;
                let dentro = cx >= grupo.x0 - 1.0 && cx <= grupo.x1 + 1.0;
                if dentro {
                    pag.imagenes_usadas.insert(*idx);
                }
                dentro
            })
            .map(|(_, img)| *img)
            .collect();
        imgs.sort_by(|a, b| {
            a.y.partial_cmp(&b.y)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let bandas = bandas_imagenes(&imgs);
        let mut bloques_grupo: Vec<(Bloque, f32)> = Vec::new();
        let mut usados: Vec<bool> = vec![false; bandas.len()];
        // Resuelve el medio de una imagen (lo registra si es nuevo).
        for (bloque, y) in bloques {
            while let Some((k, banda)) = bandas
                .iter()
                .enumerate()
                .find(|(k, (y0, _))| !usados[*k] && *y0 < y)
            {
                let _ = k;
                let (_y0, lista) = banda;
                let mut fila: Vec<(usize, f32, f32, Option<String>)> = Vec::new();
                for img in lista {
                    let idx = if let Some(i) = estado.medios_por_objeto.get(&clave_medio(img)) {
                        *i
                    } else {
                        let i = estado.doc.medios.len();
                        estado.doc.medios.push(Medio {
                            datos: img.datos.clone(),
                            formato: img.formato,
                        });
                        estado.medios_por_objeto.insert(clave_medio(img), i);
                        i
                    };
                    estado.reporte.imagenes += 1;
                    fila.push((idx, img.ancho_pt, img.alto_pt, img.descripcion.clone()));
                }
                let x0_banda = lista
                    .iter()
                    .map(|i| i.x)
                    .fold(f32::INFINITY, f32::min);
                let x1_banda = lista
                    .iter()
                    .map(|i| i.x + i.ancho_pt)
                    .fold(0.0f32, f32::max);
                let alineacion =
                    alineacion_imagen(x0_banda, x1_banda, pagina.ancho_efectivo());
                // (v0.40) La fila se comprueba que quepa en el ancho
                // útil: si no cabe, cada foto sale anclada en su
                // posición medida (ver bloques_para_banda).
                let ancho_util = (pagina.ancho_efectivo()
                    - estado.doc.margenes.1
                    - estado.doc.margenes.3)
                    .max(100.0);
                for (bloque_img, y_img) in
                    bloques_para_banda(lista, fila, alineacion, ancho_util, estado.doc.margenes.3)
                {
                    bloques_grupo.push((bloque_img, y_img));
                }
                usados[k] = true;
            }
            bloques_grupo.push((bloque, y));
        }
        // Bandas que quedan después del último bloque del grupo.
        for (k, (_y0, lista)) in bandas.iter().enumerate() {
            if usados[k] {
                continue;
            }
            let mut fila: Vec<(usize, f32, f32, Option<String>)> = Vec::new();
            for img in lista {
                let idx = if let Some(i) = estado.medios_por_objeto.get(&clave_medio(img)) {
                    *i
                } else {
                    let i = estado.doc.medios.len();
                    estado.doc.medios.push(Medio {
                        datos: img.datos.clone(),
                        formato: img.formato,
                    });
                    estado.medios_por_objeto.insert(clave_medio(img), i);
                    i
                };
                estado.reporte.imagenes += 1;
                fila.push((idx, img.ancho_pt, img.alto_pt, img.descripcion.clone()));
            }
            let x0_banda = lista
                .iter()
                .map(|i| i.x)
                .fold(f32::INFINITY, f32::min);
            let x1_banda = lista
                .iter()
                .map(|i| i.x + i.ancho_pt)
                .fold(0.0f32, f32::max);
            let alineacion =
                alineacion_imagen(x0_banda, x1_banda, pagina.ancho_efectivo());
            // (v0.40) La fila se comprueba que quepa en el ancho
            // útil: si no cabe, cada foto sale anclada en su
            // posición medida (ver bloques_para_banda).
            let ancho_util =
                (pagina.ancho_efectivo() - estado.doc.margenes.1 - estado.doc.margenes.3).max(100.0);
            for (bloque_img, y_img) in
                bloques_para_banda(lista, fila, alineacion, ancho_util, estado.doc.margenes.3)
            {
                bloques_grupo.push((bloque_img, y_img));
            }
        }
        // Dibujos de vectores de este grupo (v0.9): se rasterizan a
        // PNG y se intercalan por su y con los bloques del grupo.
        // Un dibujo pertenece al grupo si su centro cae dentro de
        // su columna; si no cae en ninguno, sale al final de la
        // página (ver abajo).
        for (idx_dib, dib) in pagina.dibujos.iter().enumerate() {
            if pag.dibujos_usados.contains(&idx_dib) {
                continue;
            }
            // (v0.41, punto 2) El centro se mide con la caja como
            // se pintó: el recorte CropBox mueve el borde de un
            // dibujo que cruza el borde visible y su centro
            // recortado puede caer en otra columna (o fuera de
            // todas) que el centro real; los grupos se miden
            // sobre el texto, sin recortar.
            let (dpx0, _, dpx1, _) = rect_pintado_dibujo(dib);
            let cx = (dpx0 + dpx1) / 2.0;
            if cx < grupo.x0 - 1.0 || cx > grupo.x1 + 1.0 {
                continue;
            }
            // Se marca como usado aunque bloque_dibujo lo descarte
            // (v0.21): si no, el dibujo se reintentaría en el
            // siguiente grupo y en el repaso final, contando el
            // descarte varias veces y rasterizándolo de nuevo.
            let bloque = bloque_dibujo(
                dib,
                pag.diapositiva,
                !pag.fondos_pagina_actual.is_empty(),
                &pagina.imagenes,
                pagina.ancho_efectivo(),
                pagina.cropbox.map(|c| c.1).unwrap_or(0.0),
                &pagina.fragmentos,
                y_cuerpo_max_pagina(pagina),
                &mut estado.doc,
                &mut estado.reporte,
                ctx.config,
            );
            pag.dibujos_usados.insert(idx_dib);
            if let Some(bloque) = bloque {
                // Fusión forma+imagen en una fila (v0.22): un
                // rectángulo con relleno en línea, lado a lado con
                // una banda de imágenes de su misma altura, es una
                // sola fila (la portada del Cosmos: panel gris +
                // foto). Sin ella, cada mitad sale en su propio
                // párrafo y se apilan en vertical. Solo rectángulos
                // con relleno, sin anclar (en diapositivas la
                // posición absoluta manda y no se toca).
                let fusionado = if !pag.diapositiva {
                    match &bloque {
                        Bloque::Forma {
                            forma: crate::pdf_entrada::FormaNativa::Rectangulo,
                            anclado: false,
                            color_relleno: Some(_),
                            ..
                        } => fusionar_forma_en_banda(
                            dib,
                            &bloque,
                            &bandas,
                            &mut bloques_grupo,
                            pagina.ancho_efectivo(),
                        ),
                        _ => false,
                    }
                } else {
                    false
                };
                if !fusionado {
                    let pos = bloques_grupo
                        .iter()
                        .position(|(_, y)| *y > dib.y)
                        .unwrap_or(bloques_grupo.len());
                    bloques_grupo.insert(pos, (bloque, dib.y));
                }
            }
        }
        pag.bloques_pagina.extend(bloques_grupo);
    }
    }

/// (v0.97, R152) Dibujos, tarjetas e imágenes fuera de grupo, texto girado, página sin texto, notas sin referencia, cuadros, texto libre y marcadores.
/// Extraído verbatim de `procesar_pagina_documento`.
/// (v0.97, R152) Texto girado, página sin texto, notas sin
/// referencia, cuadros de texto, texto libre y marcadores de la
/// página. Extraído verbatim de `restos_pagina`.
fn restos_finales_pagina<'a>(
    ctx: &ContextoReconstruccion,
    estado: &mut EstadoReconstruccion,
    pag: &mut PaginaEnCurso<'a>,
    indice_pagina: usize,
    pagina: &'a crate::pdf_entrada::PaginaExtraida,
) {
// --- Texto girado al final de la página ---
if !pag.rotados.is_empty() {
    let y0 = pag.rotados.iter().map(|f| f.y).fold(f32::INFINITY, f32::min);
    // Texto vertical (WMode 1, v0.25): sus coordenadas son
    // híbridas (x en espacio del autor, y en pantalla) y la
    // sonda las traspondría mal; además una columna vertical
    // nunca es celda de tabla. Se aparta de la sonda y se
    // reconstruye por su lado; la sonda solo exige que TODOS
    // los rotados no verticales queden en la tabla.
    let (verticales, resto): (Vec<Fragmento>, Vec<Fragmento>) =
        pag.rotados.iter().cloned().partition(|f| f.vertical);
    // (v0.71, R56) Solo en fiel y sin /Rotate el sello lateral
    // rotado sale como cuadro girado; en limpio o página
    // girada se horizontaliza como siempre.
    let lateral = if ctx.config.modo == ModoSalida::Fiel && pagina.rotacion == 0 {
        Some((pagina.ancho_efectivo(), estado.doc.margenes.3, estado.doc.margenes.1))
    } else {
        None
    };
    if let Some(tabla) = tabla_en_rotados(&resto, pagina, ctx.config) {
        // Tabla con bordes en página girada (v0.23): sale como
        // tabla en vez de párrafos. La sonda solo acepta si
        // TODOS los rotados no verticales quedan en la tabla.
        estado.reporte.tablas += 1;
        if let Bloque::Tabla { filas, .. } = &tabla {
            estado.reporte.filas_tabla += filas.len();
        }
        pag.bloques_pagina.push((tabla, y0));
        pag.bloques_pagina.extend(
            reconstruir_rotados(&verticales, &mut estado.listas, ctx.config, lateral)
                .into_iter()
                .map(|(b, _)| (b, y0)),
        );
    } else {
        pag.bloques_pagina.extend(
            reconstruir_rotados(&pag.rotados, &mut estado.listas, ctx.config, lateral)
                .into_iter()
                .map(|(b, _)| (b, y0)),
        );
    }
}

// --- Página sin texto: solo imagen, o aviso ---
// Una página con campos de formulario (v0.15) no lleva el
// marcador aunque sus campos estén vacíos: el formulario está
// en el reporte y la página no está vacía de contenido.
if pag.bloques_pagina.is_empty() && !pagina.tiene_campos {
    if !pag.imagenes_contenido.is_empty() {
        let mut imgs_ord: Vec<&ImagenExtraida> =
            pag.imagenes_contenido.iter().copied().collect();
        imgs_ord.sort_by(|a, b| {
            a.y.partial_cmp(&b.y)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for (_y0, lista) in bandas_imagenes(&imgs_ord) {
            let x0_banda = lista
                .iter()
                .map(|i| i.x)
                .fold(f32::INFINITY, f32::min);
            let x1_banda = lista
                .iter()
                .map(|i| i.x + i.ancho_pt)
                .fold(0.0f32, f32::max);
            let alineacion =
                alineacion_imagen(x0_banda, x1_banda, pagina.ancho_efectivo());
            let mut fila: Vec<(usize, f32, f32, Option<String>)> = Vec::new();
            for img in &lista {
                let idx = if let Some(i) = estado.medios_por_objeto.get(&clave_medio(img)) {
                    *i
                } else {
                    let i = estado.doc.medios.len();
                    estado.doc.medios.push(Medio {
                        datos: img.datos.clone(),
                        formato: img.formato,
                    });
                    estado.medios_por_objeto.insert(clave_medio(img), i);
                    i
                };
                estado.reporte.imagenes += 1;
                fila.push((idx, img.ancho_pt, img.alto_pt, img.descripcion.clone()));
            }
            // (v0.40) Igual que en el grupo: la fila se
            // comprueba que quepa (ver bloques_para_banda).
            let ancho_util = (pagina.ancho_efectivo()
                - estado.doc.margenes.1
                - estado.doc.margenes.3)
                .max(100.0);
            for (bloque_img, y_img) in
                bloques_para_banda(&lista, fila, alineacion, ancho_util, estado.doc.margenes.3)
            {
                pag.bloques_pagina.push((bloque_img, y_img));
            }
        }
    } else {
        // Página vacía (sin texto ni imagen, v0.17): ya NO se
        // escribe el marcador "[Página sin texto convertible
        // en esta versión]" en el cuerpo del documento: era
        // contenido inventado, contra la regla de no inventar
        // nada que el PDF no tiene. La página simplemente no
        // aporta bloques y el aviso queda solo en el reporte
        // ("Páginas vacías (sin texto ni imagen)").
        estado.reporte.paginas_solo_imagen += 1;
    }
}

// --- Notas sin referencia: cuadro de texto anclado (v0.43, punto D) ---
// Antes salían como párrafos sueltos al final de la página: en
// el flujo arrancan en el margen izquierdo y se cruzan con la
// imagen del sello o del QR (boleta: «Autoridad educativa:»
// etc. van a la derecha del QR, x≈70, no en el margen). Ahora
// van en un cuadro de texto anclado en su posición medida,
// junto a su bloque, sin borde ni relleno (el PDF no los
// dibuja). Su y es la base de la nota en el espacio visual;
// insertarlas ordenadas mantiene bloques_pagina ordenada por y.
for (_, corridas, x0, x1, y) in std::mem::take(&mut pag.notas_sin_referencia) {
    let tam_nota = corridas
        .iter()
        .map(|c| c.tamano)
        .fold(0.0f32, f32::max);
    let bloque_nota = Bloque::CuadroTexto {
        x_pt: x0,
        y_pt: (y - tam_nota).max(0.0),
        ancho_pt: (x1 - x0).max(tam_nota),
        alto_pt: tam_nota * 1.4,
        parrafos: vec![ParrafoTexto {
            corridas,
            estilo: Estilo::Normal,
            lista: None,
            centrado: false,
        }],
        borde: None,
        relleno: None,
        // (fusión v0.43) La nota no va sobre una foto.
        sobre_foto: false,
        rotacion_grados: 0.0,
        // (v0.53) Ancla absoluta por defecto; el pase de
        // anclaje la pasa a párrafo fuera de diapositivas.
        ancla_parrafo: false,
        anclado: true,
        espacio_antes_pt: 0.0,
        radio_pt: 0.0,
    };
    let pos = pag.bloques_pagina
        .iter()
        .position(|(_, y2)| *y2 > y)
        .unwrap_or(pag.bloques_pagina.len());
    pag.bloques_pagina.insert(pos, (bloque_nota, y));
}

// Los cuadros de texto detectados van en orden de y con el resto
// de la página. (v0.48, W4-1) Un cuadro cuyo texto ya vive en
// las celdas de tabla de la página no se emite: su texto ya
// está en la tabla y su relleno ya es el sombreado de la
// celda (la banda «CAMPOS FORMATIVOS» tapaba el título de
// la página siguiente).
let mut cuadros_duplicados = 0usize;
for (bloque, y) in pag.cuadros_texto.drain(..) {
    if cuadro_duplica_celda(&bloque, &pag.bloques_pagina) {
        cuadros_duplicados += 1;
        continue;
    }
    let pos = pag.bloques_pagina
        .iter()
        .position(|(_, y2)| *y2 > y)
        .unwrap_or(pag.bloques_pagina.len());
    pag.bloques_pagina.insert(pos, (bloque, y));
}
if cuadros_duplicados > 0 {
    estado.reporte.cuadros_duplicados_celda += cuadros_duplicados;
    estado.reporte.avisos.push(format!(
        "Página {}: {} cuadro(s) de texto duplicado(s) con celdas de tabla no se emitieron (su texto ya está en la tabla).",
        pagina.numero, cuadros_duplicados
    ));
}

// Texto libre de anotaciones /FreeText (v0.11): cuadro de texto
// en su rectángulo, con el borde y el tamaño del /DA.
for anot in pagina
    .anotaciones
    .iter()
    .filter(|a| a.tipo == TipoAnotacion::TextoLibre)
{
    if anot.contenido.trim().is_empty() {
        estado.reporte.anotaciones_sin_equivalente += 1;
        estado.reporte.avisos.push(format!(
            "Página {}: un texto libre vacío no se convirtió.",
            pagina.numero
        ));
        continue;
    }
    let tam = anot.tamano_texto.unwrap_or(11.0);
    let color_texto = anot.color_texto.or(anot.color);
    let parrafos: Vec<ParrafoTexto> = anot
        .contenido
        .lines()
        .map(|linea| ParrafoTexto {
            corridas: vec![Corrida {
                texto: linea.to_string(),
                negrita: false,
                cursiva: false,
                subrayado: false,
                tachado: false,
                vert_align: VertAlign::Ninguno,
                resaltado: None,
                tamano: tam,
                fuente: "Helvetica".to_string(),
                color: color_texto,
                enlace: None,
                enlace_interno: None,
                nota_pie: None,
                campo_formulario: None,
                lang: None,
                    
                espaciado_letra_pt: 0.0,
            }],
            estilo: Estilo::Normal,
            lista: None,
            centrado: false,
        })
        .collect();
    let y_arriba = pagina.alto_efectivo() - anot.y1;
    let cuadro = Bloque::CuadroTexto {
        x_pt: anot.x0,
        y_pt: y_arriba,
        ancho_pt: (anot.x1 - anot.x0).max(10.0),
        alto_pt: (anot.y1 - anot.y0).max(10.0),
        parrafos,
        borde: anot.color.map(|c| (c, anot.grosor_borde.unwrap_or(1.0))),
        relleno: None,
        // Anotación /FreeText: como antes (su texto claro se
        // oscurece en el post-pase si no lleva fondo).
        sobre_foto: false,
        rotacion_grados: 0.0,
        // (v0.53) Ancla absoluta por defecto; el pase de
        // anclaje la pasa a párrafo fuera de diapositivas.
        ancla_parrafo: false,
        anclado: true,
        espacio_antes_pt: 0.0,
        radio_pt: 0.0,
    };
    let pos = pag.bloques_pagina
        .iter()
        .position(|(_, y)| *y > y_arriba)
        .unwrap_or(pag.bloques_pagina.len());
    pag.bloques_pagina.insert(pos, (cuadro, y_arriba));
    estado.reporte.cuadros_texto += 1;
}

// Marcador interno (v0.15, Paquete C): si esta página del
// PDF es destino de un enlace /GoTo o de un destino con
// nombre, abre con un marcador "dest_N". Va al inicio de sus
// bloques, salvo en la portada, donde va tras la imagen de
// portada (el escritor consume el bloque 0 como portada y un
// marcador antes rompería esa lectura).
// (v0.32) Un pliego partido comparte número en sus dos
// mitades: el marcador solo se emite una vez por número.
if ctx.destinos_paginas.contains(&pagina.numero)
    && estado.marcadores_emitidos.insert(pagina.numero)
{
    let marcador = Bloque::Marcador {
        nombre: format!("dest_{}", pagina.numero),
    };
    let pos = if ctx.es_portada && indice_pagina == 0 {
        1.min(pag.bloques_pagina.len())
    } else {
        0
    };
    pag.bloques_pagina.insert(pos, (marcador, 0.0));
    estado.reporte.marcadores += 1;
}
// (v0.75, R72) Marcadores del índice del PDF que apuntan
// a esta página: navegación heredada, sin índice visible.
for (k, (_titulo, pg, _nivel)) in ctx.indice_marcadores.iter().enumerate() {
    if *pg == pagina.numero {
        pag.bloques_pagina.insert(
            0,
            (
                Bloque::Marcador {
                    nombre: format!("indice_{}", k + 1),
                },
                0.0,
            ),
        );
        estado.reporte.marcadores += 1;
    }
}
}

fn restos_pagina<'a>(
    ctx: &ContextoReconstruccion,
    estado: &mut EstadoReconstruccion,
    pag: &mut PaginaEnCurso<'a>,
    indice_pagina: usize,
    pagina: &'a crate::pdf_entrada::PaginaExtraida,
) {
    // Dibujos que no cayeron en ningún grupo (al margen, o página
    // sin texto): van al final de la página, en orden de y. En
    // diapositivas la posición absoluta los pone en su sitio aunque
    // el bloque quede al final; en documentos normales quedan en
    // línea tras el último párrafo de la página.
    let mut restantes: Vec<&crate::pdf_entrada::DibujoVectorial> = pagina
        .dibujos
        .iter()
        .enumerate()
        .filter(|(i, _)| !pag.dibujos_usados.contains(i))
        .map(|(_, d)| d)
        .collect();
    restantes.sort_by(|a, b| {
        a.y.partial_cmp(&b.y)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for dib in restantes {
        if let Some(bloque) = bloque_dibujo(
            dib,
            pag.diapositiva,
            !pag.fondos_pagina_actual.is_empty(),
            &pagina.imagenes,
            pagina.ancho_efectivo(),
            pagina.cropbox.map(|c| c.1).unwrap_or(0.0),
            &pagina.fragmentos,
            y_cuerpo_max_pagina(pagina),
            &mut estado.doc,
            &mut estado.reporte,
            ctx.config,
        ) {
            pag.bloques_pagina.push((bloque, dib.y));
        }
    }

    // Tarjetas (v0.43, punto 6b; v0.46, WF para los rectángulos
    // sólidos): un degradado o un `re` sólido con texto encima
    // en una diapositiva es la caja de color de ese texto y sale
    // como forma anclada detrás, en su caja medida (la portada
    // del Cosmos: la caja del título, que salía como sombreado
    // gris claro C9CCCE a todo lo ancho del párrafo). Se
    // insertan por su y, como los dibujos restantes; el
    // sombreado de párrafo de esas tarjetas ya se quitó en
    // `reconstruir_pagina` (no se duplica el fondo). Las cajas
    // de las tarjetas se guardan para el post-pase de texto
    // claro de la página (un texto claro sobre una tarjeta
    // conserva su color).
    pag.cajas_tarjeta_pagina = Vec::new();
    let (formas_deg, formas_rel) = formas_tarjeta(pagina, pag.diapositiva);
    insertar_tarjetas(
        &mut pag.bloques_pagina,
        formas_deg,
        &mut estado.reporte.tarjetas_degradado,
        &mut pag.cajas_tarjeta_pagina,
    );
    insertar_tarjetas(
        &mut pag.bloques_pagina,
        formas_rel,
        &mut estado.reporte.tarjetas_relleno,
        &mut pag.cajas_tarjeta_pagina,
    );

    // Imágenes que no cayeron en ningún grupo (v0.16): figuras de
    // ancho completo entre columnas (su centro cae en el canal
    // entre columnas) o más anchas que la columna. Antes se
    // descartaban en silencio (30 en el 2404); ahora salen como su
    // propio bloque que abarca las columnas, insertadas por su y
    // con el resto de la página (igual que los cuadros de texto y
    // los dibujos restantes). En diapositivas la posición absoluta
    // las pone en su sitio; en documentos normales quedan en línea
    // en su altura. Si la página no tenía texto, este bloque evita
    // además que la rama de "página sin texto" las vuelva a emitir.
    let restantes_imgs: Vec<&ImagenExtraida> = pag.imagenes_contenido
        .iter()
        .enumerate()
        .filter(|(idx, _)| !pag.imagenes_usadas.contains(idx))
        .map(|(_, img)| *img)
        .collect();
    if !restantes_imgs.is_empty() {
        estado.reporte.imagenes_ancho_completo += restantes_imgs.len();
        for (_y0, lista) in bandas_imagenes(&restantes_imgs) {
            let x0_banda = lista
                .iter()
                .map(|i| i.x)
                .fold(f32::INFINITY, f32::min);
            let x1_banda = lista
                .iter()
                .map(|i| i.x + i.ancho_pt)
                .fold(0.0f32, f32::max);
            let alineacion =
                alineacion_imagen(x0_banda, x1_banda, pagina.ancho_efectivo());
            let mut fila: Vec<(usize, f32, f32, Option<String>)> = Vec::new();
            for img in &lista {
                let idx = if let Some(i) = estado.medios_por_objeto.get(&clave_medio(img)) {
                    *i
                } else {
                    let i = estado.doc.medios.len();
                    estado.doc.medios.push(Medio {
                        datos: img.datos.clone(),
                        formato: img.formato,
                    });
                    estado.medios_por_objeto.insert(clave_medio(img), i);
                    i
                };
                estado.reporte.imagenes += 1;
                fila.push((idx, img.ancho_pt, img.alto_pt, img.descripcion.clone()));
            }
            // (v0.40) Igual que en el grupo: la fila se comprueba
            // que quepa (ver bloques_para_banda).
            let ancho_util =
                (pagina.ancho_efectivo() - estado.doc.margenes.1 - estado.doc.margenes.3).max(100.0);
            for (bloque_img, y_img) in
                bloques_para_banda(&lista, fila, alineacion, ancho_util, estado.doc.margenes.3)
            {
                let pos = pag.bloques_pagina
                    .iter()
                    .position(|(_, y)| *y > y_img)
                    .unwrap_or(pag.bloques_pagina.len());
                pag.bloques_pagina.insert(pos, (bloque_img, y_img));
            }
        }
    }

    restos_finales_pagina(ctx, estado, pag, indice_pagina, pagina);
}

/// (v0.97, R152) Post-pases de página: figura lateral, texto en forma, espaciado, capítulo, panel, lado a lado, texto claro y anclas relativas.
/// Extraído verbatim de `procesar_pagina_documento`.
fn postpases_pagina<'a>(
    ctx: &ContextoReconstruccion,
    estado: &mut EstadoReconstruccion,
    pag: &mut PaginaEnCurso<'a>,
    _indice_pagina: usize,
    pagina: &'a crate::pdf_entrada::PaginaExtraida,
) {
    // Figuras en columna lateral (v0.31): el rectángulo de color
    // de la columna se suprime y la figura y la leyenda se
    // estrechan a su ancho con el mismo fondo. Va antes del
    // espaciado, para que el hueco se recalcule sin el rectángulo.
    // En modo limpio (v0.43) se salta: sin columna lateral que
    // recoger, la figura queda a ancho completo.
    if ctx.config.modo == ModoSalida::Fiel {
        estado.reporte.figuras_en_columna += recoger_figuras_en_columna(
            &mut pag.bloques_pagina,
            pagina.ancho_efectivo(),
            pagina.alto_efectivo(),
            estado.doc.margenes,
        );
    }
    // (v0.60, R12) Texto dentro de una forma: los párrafos cuyos
    // fragmentos caen enteramente dentro de una forma en línea
    // (elipse, rectángulo o triángulo) se emiten dentro de la
    // forma, no como párrafos sueltos bajo ella. Va antes del
    // espaciado, para que el hueco se recalcule sin esos
    // párrafos (el hueco pasa a ser forma → siguiente bloque).
    if ctx.config.modo == ModoSalida::Fiel {
        recoger_texto_en_formas(
            &mut pag.bloques_pagina,
            &pagina.fragmentos,
            pagina.ancho_efectivo(),
        );
        // (v0.72, R58) Nombre dentro de su caja de diagrama:
        // el texto corto dentro de una forma cerrada anclada
        // va en la forma, no en la celda/párrafo suelto que
        // Word separa de ella al repaginar.
        recoger_nombres_en_cajas(&mut pag.bloques_pagina, &pagina.fragmentos);
        // (v0.77, R81) Rótulos de la lámina anclados en su
        // coordenada (flechas, etiquetas sueltas, línea de
        // fuentes), no párrafos de flujo que repaginan.
        let es_diagrama = es_pagina_diagrama_bloques(&pag.bloques_pagina);
        estado.reporte.cuadros_texto += anclar_rotulos_diagrama(
            &mut pag.bloques_pagina,
            &pagina.fragmentos,
            es_diagrama,
        );
        // (v0.62, R23) Etiquetas de figuras vectoriales agrupadas:
        // los rótulos de letra pequeña dentro de la caja de un
        // dibujo rasterizado se emiten como cuadros de texto
        // anclados sobre la figura, no como párrafos sueltos.
        estado.reporte.cuadros_texto += recoger_etiquetas_en_dibujos(
            &mut pag.bloques_pagina,
            &pagina.fragmentos,
            ctx.config,
        );
        // (v0.77, R82) Segunda pasada de nombres en cajas:
        // los cuadros creados por los pases anteriores
        // (etiquetas de dibujo, rótulos anclados) pueden caer
        // dentro de una cápsula vacía que se emite después y
        // la tapaba (Secanías: nombre bajo su cápsula). El
        // texto pasa a la forma superior que lo contiene.
        recoger_nombres_en_cajas(&mut pag.bloques_pagina, &pagina.fragmentos);
    }
    // (v0.39) Pies partidos por etiquetas o por un cambio de
    // sección: se unen en un solo párrafo antes de que
    // unir_figura_con_pie ponga el keepNext en la imagen (que
    // debe ver el pie ya unido como bloque siguiente).
    estado.reporte.pies_unidos += unir_pie_partido(&mut pag.bloques_pagina);
    // (v0.37) Figura y pie viajan juntos (ver
    // unir_figura_con_pie): la imagen lleva keepNext con su pie
    // para no partirse de él entre páginas.
    estado.reporte.figuras_unidas_pie += unir_figura_con_pie(&mut pag.bloques_pagina);
    // Huecos verticales alrededor de imágenes (v0.19): el
    // post-pase mide los huecos entre bloques consecutivos de
    // esta página y los escribe como espacio antes (de la
    // imagen o del párrafo que la sigue). Va aquí, con los
    // bloques ya ordenados y antes de pasarlos al documento.
    espaciado_alrededor_imagenes(&mut pag.bloques_pagina, pagina.es_panel_impuesto);
    // (v0.58) El hueco entre dos párrafos se cuenta una sola
    // vez: descuenta del después el antes del siguiente.
    descontar_antes_siguiente(&mut pag.bloques_pagina, pagina.es_panel_impuesto);
    // Página de capítulo (v0.35): banda a sangre + título sobre
    // su borde inferior + cuerpo en columna angosta. Va tras el
    // espaciado (pone a cero el espacio antes del título, que el
    // espaciador sustituye) y antes de pasar los bloques al
    // documento. En modo limpio (v0.43) se salta entero: es el
    // post-pase más posicional que hay y la página de capítulo
    // queda como título + cuerpo a ancho completo.
    if ctx.config.modo == ModoSalida::Fiel {
        estado.reporte.paginas_capitulo += ajustar_pagina_capitulo(
            &mut pag.bloques_pagina,
            pagina,
            estado.doc.margenes,
            estado.doc.paso_cuerpo,
            estado.doc.despues_cuerpo_pt,
            ctx.config,
        );
    }
    // (v0.47, WC) Panel impuesto (portada): sangría izquierda
    // medida (ver ajustar_pagina_panel). Va tras
    // ajustar_pagina_capitulo (sus sangrías mandan donde las
    // puso) y antes de anclar_lado_a_lado (respeta las sangrías
    // ya puestas). En modo limpio se salta entero: es
    // posicional, como el capítulo.
    if ctx.config.modo == ModoSalida::Fiel {
        estado.reporte.sangrias_panel += ajustar_pagina_panel(
            &mut pag.bloques_pagina,
            pagina,
            estado.doc.paso_cuerpo,
            estado.doc.despues_cuerpo_pt,
        );
    }
    // (v0.40) Lado a lado con imágenes ancladas (ver
    // anclar_lado_a_lado): las fotos que van junto a texto o a
    // otra foto se anclan en su posición medida y el texto
    // conserva su columna medida. Va tras ajustar_pagina_capitulo
    // (respeta sus sangrías y su espaciador) y antes de pasar
    // los bloques al documento. En modo limpio (v0.43) se salta
    // entero: sus anclas medidas son exactamente lo que el modo
    // limpio no quiere.
    let (figuras, pies) = if ctx.config.modo == ModoSalida::Fiel {
        anclar_lado_a_lado(
            &mut pag.bloques_pagina,
            pagina,
            estado.doc.margenes,
            estado.doc.paso_cuerpo,
            estado.doc.despues_cuerpo_pt,
            ctx.config,
        )
    } else {
        (0, 0)
    };
    estado.reporte.figuras_ancladas += figuras;
    estado.reporte.pies_anclados += pies;
    // (v0.79, R101) Sangría de media página dentro de región a
    // dos columnas (centrado en mitad / panel): la columna ya
    // posiciona el párrafo; una sangría >= ancho de columna
    // lo aplasta contra el borde (ecuación q en vertical).
    {
        let ancho_util = pagina.ancho_efectivo() - estado.doc.margenes.3 - estado.doc.margenes.1;
        let mut en_columnas = false;
        for (b, _) in pag.bloques_pagina.iter_mut() {
            match b {
                Bloque::CambioColumnas { num, minimo, .. } if *num >= 2 && !*minimo => {
                    en_columnas = true;
                }
                Bloque::CambioColumnas { num: 1, .. } => en_columnas = false,
                Bloque::Parrafo {
                    sangria_izquierda_pt,
                    sangria_derecha_pt,
                    ..
                } if en_columnas => {
                    let tope = ancho_util / 2.0 - 24.0;
                    if sangria_izquierda_pt.map_or(false, |v| v > tope) {
                        *sangria_izquierda_pt = None;
                    }
                    if sangria_derecha_pt.map_or(false, |v| v > tope) {
                        *sangria_derecha_pt = None;
                    }
                }
                _ => {}
            }
        }
    }
    // Texto claro sin fondo (v0.21): el post-pase de
    // reconstruir_pagina ya oscureció lo suyo, pero el texto
    // girado, las notas sin referencia y los cuadros de texto se
    // añaden después y no pasaron por él: se repasa aquí la
    // página completa (es idempotente: lo ya oscurecido ya no
    // es claro y lo sombreado no se toca).
    // (v0.46, WF) Las tarjetas de la página y sus fondos de
    // color son fondo real: un texto claro sobre ellos conserva
    // su color (ver `oscurecer_texto_claro_sin_fondo`).
    for idx_fondo in &pag.fondos_pagina_actual {
        let f = &estado.doc.fondos[*idx_fondo];
        pag.cajas_tarjeta_pagina.push((f.x_pt, f.y_pt, f.x_pt + f.ancho_pt, f.y_pt + f.alto_pt));
    }
    // (v0.48, W2) Fondos anclados (ver REGLA 1): un rectángulo
    // sólido anclado detrás del texto es fondo real; el texto
    // claro que cae sobre él conserva su color medido (el pie
    // de una figura perdió su sombreado en
    // recoger_figuras_en_columna porque el rectángulo da el
    // fondo, no el sombreado).
    pag.cajas_tarjeta_pagina.extend(cajas_fondos_anclados(&pag.bloques_pagina));
    estado.reporte.texto_claro_oscurecido +=
        oscurecer_texto_claro_sin_fondo(&mut pag.bloques_pagina, &pag.cajas_tarjeta_pagina);
    // (v0.53) REGLA: «Una forma nativa suelta cuya x no coincide
    // con el margen izquierdo (centrada, indentada o a la derecha)
    // se ancla a su párrafo portador, y un cuadro de texto entre
    // párrafos también, para que viajen con su texto al repaginar
    // y conserven su posición medida.» El demo: el rectángulo y
    // la elipse centrados salían en línea a la izquierda, y el
    // cuadro fijo de página se encimaba con el párrafo que fluía.
    // Una forma en el margen queda en línea (su posición en línea
    // es la del PDF). En diapositivas no se toca (la posición
    // absoluta manda). Va aquí, con los bloques ya definitivos,
    // antes de fondos_detras y del pase de anclaje.
    // (v0.76, R78) Una sola línea bajo el título (ver
    // quitar_linea_dibujada_titulo): va con los bloques ya
    // definitivos, antes de anclar. (v0.94, R148) También en
    // limpio: qué pasa — la deduplicación solo corría en fiel
    // y en limpio la regla salía dos veces (borde de párrafo
    // w:pBdr Y forma dibujada); por qué — el título lleva su
    // borde medido en ambos modos y la forma es la misma
    // línea. Queda el borde, que es lo editable.
    quitar_linea_dibujada_titulo(&mut pag.bloques_pagina);
    if !pag.diapositiva {
        let x_margen = estado.doc.margenes.3;
        for (b, _) in pag.bloques_pagina.iter_mut() {
            match b {
                Bloque::Forma {
                    anclado,
                    ancla_parrafo,
                    x_pt,
                    ..
                } if !*anclado && *x_pt > x_margen + 12.0 => {
                    *anclado = true;
                    *ancla_parrafo = true;
                }
                // (v0.71, R56) El cuadro girado lateral conserva
                // su ancla absoluta de página: es un sello en el
                // margen, no viaja con ningún párrafo.
                Bloque::CuadroTexto {
                    ancla_parrafo,
                    rotacion_grados,
                    ..
                } if *rotacion_grados == 0.0 => {
                    *ancla_parrafo = true;
                }
                _ => {}
            }
        }
    }
    // (v0.43, punto 4) Fragmentos de símbolos (ˆ ˜ ✦) en párrafo
    // propio: se funden con el párrafo normal vecino. Va tras los
    // demás post-pases, con los bloques ya definitivos.
    estado.reporte.fragmentos_fusionados += fusionar_fragmentos(&mut pag.bloques_pagina);
    // (v0.43, punto 2) Fondos detrás: cualquier rectángulo de
    // relleno sólido anclado va detrás del texto (ver
    // fondos_detras), venga del pase que venga. Va aquí, con los
    // bloques ya definitivos, tras el último pase que ancla.
    if ctx.config.modo == ModoSalida::Fiel {
        fondos_detras(&mut pag.bloques_pagina);
        // (v0.61, R14) Fondos duplicados de tabla: un rectángulo
        // anclado que es el fondo de una fila sombreada no se
        // emite también como forma (ver
        // quitar_fondos_duplicados_de_tabla). Va aquí, con las
        // coordenadas todavía absolutas de página.
        estado.reporte.fondos_duplicados_quitados +=
            quitar_fondos_duplicados_de_tabla(&mut pag.bloques_pagina);
    }
    // (v0.43, Trabajador B) Anclas relativas al párrafo: las
    // formas y fotos de figura marcadas con ancla_parrafo pasan
    // de coordenadas absolutas de página a desplazamientos desde
    // su párrafo portador, y se reserva en el flujo la altura de
    // las fotos (ver anclar_a_parrafo). Va aquí, con los bloques
    // ya definitivos, tras fondos_detras. En modo limpio se
    // salta entero: sus anclas medidas son exactamente lo que el
    // modo limpio no quiere (y normalizar_modo_limpio las pasa a
    // en línea de todas formas).
    if ctx.config.modo == ModoSalida::Fiel {
        // (v0.48, W2) Cajas de texto medidas de la página para
        // la franja vacía del anclaje a pie (REGLA 2): un
        // párrafo de una sola línea conserva su x medida, y
        // sus fragmentos dicen si cae bajo el fondo o fuera
        // de él (un crédito de la otra columna no debe
        // bloquear la devolución de un panel que no lo cubre).
        // Solo texto horizontal, con tinta.
        let cajas_texto: Vec<(f32, f32, f32, f32)> = pagina
            .fragmentos
            .iter()
            .filter(|f| !f.texto.trim().is_empty() && f.angulo == 0.0 && !f.vertical)
            .map(|f| (f.x, f.x + f.ancho, f.y - f.tamano, f.y + 0.3 * f.tamano))
            .collect();
        // (v0.76, R76) En una lámina de diagrama (modo fiel)
        // los objetos del diagrama se anclan a la PÁGINA con
        // sus coordenadas del PDF, no al párrafo portador:
        // qué pasa — 51 objetos del árbol iban margin/paragraph
        // y caían fuera de sitio al repaginar el flujo; por qué
        // importa — la lámina ya cierra con salto (R58/R67), su
        // geometría es la de la página y el ancla a párrafo
        // solo añade el desplazamiento del portador. La prosa
        // no entra: la señal exige pocos párrafos (≤12).
        let diagrama = es_pagina_diagrama_bloques(&pag.bloques_pagina);
        let (anclas, huecos, reanclados) = anclar_a_parrafo(
            &mut pag.bloques_pagina,
            estado.doc.margenes,
            pagina.ancho_efectivo(),
            Some(&cajas_texto),
            diagrama,
        );
        estado.reporte.anclas_a_parrafo += anclas;
        estado.reporte.huecos_fotos += huecos;
        estado.reporte.fondos_reanclados_a_pie += reanclados;
        // (v0.59, R7) Segunda pasada de huecos: las formas y
        // cuadros que `anclar_a_parrafo` puso en línea no tenían
        // antes medido (la primera pasada los vio anclados). La
        // pasada es idempotente: solo escribe donde el antes es
        // 0, así que lo ya medido no cambia.
        espaciado_alrededor_imagenes(&mut pag.bloques_pagina, pagina.es_panel_impuesto);
        // (v0.80, R105) El hueco de la figura se paga una vez:
        // descuenta del espaciador de la racha lo que el flujo
        // ya paga en su intervalo. Nunca en lámina de diagrama
        // (su espaciador es correspondencia) ni en panel.
        if !diagrama && !pagina.es_panel_impuesto {
            estado.reporte.huecos_ya_pagados += descontar_hueco_ya_pagado(&mut pag.bloques_pagina);
            estado.reporte.huecos_ya_pagados += topar_doble_paga_columnas(&mut pag.bloques_pagina);
        }
    }
    }

/// (v0.97, R152) Continuación de columnas, volcado de bloques al documento, salto de página y cambio de sección.
/// Extraído verbatim de `procesar_pagina_documento`.
/// (v0.97, R152) Volcado de los bloques de la página al documento,
/// comentarios anclados, fondos de la sección, cambio de formato o
/// fondo y salto de página. Extraído verbatim de
/// `cierre_pagina_documento`.
fn volcar_pagina_documento<'a>(
    ctx: &ContextoReconstruccion,
    estado: &mut EstadoReconstruccion,
    pag: &mut PaginaEnCurso<'a>,
    indice_pagina: usize,
    pagina: &'a crate::pdf_entrada::PaginaExtraida,
) {
// Posiciones de los párrafos de esta página (para anclar los
// comentarios de texto a su párrafo): se calculan aquí, con
// los bloques ya definitivos — las inserciones de marcador,
// capítulo y anclas desplazan los índices.
let parrafos_pagina: Vec<(usize, f32)> = pag.bloques_pagina
    .iter()
    .enumerate()
    .filter_map(|(i, (b, y))| {
        if matches!(b, Bloque::Parrafo { .. }) {
            Some((i, *y))
        } else {
            None
        }
    })
    .collect();
let base_bloques = estado.doc.bloques.len();
// (v0.42) Página de cada cierre de sección de esta página,
// en orden de bloques: todos los cierres fluyen por aquí
// (los de región se crean al procesar la página; el
// CambioSeccion se registra donde se empuja, más abajo).
for (b, _) in &pag.bloques_pagina {
    if matches!(
        b,
        Bloque::CambioColumnas { .. } | Bloque::CambioSeccion { .. }
    ) {
        estado.cierres_pagina.push((indice_pagina + 1) as u32);
    }
}
// (v0.55, REGLA 1) Se decide aquí, con la y de cada bloque:
// el extend la pierde al volcar los bloques en doc.bloques
// (y el CambioSeccion que se empuja después no cuenta: el
// ayudante lo salta). En modo limpio el salto sigue siendo
// incondicional (su normalización ya lo quita salvo antes de
// un H1).
// (v0.56) El fondo del bloque repetido de esta página (pie o
// encabezado que vive en la parte header/footer) también
// cuenta como contenido al medir el hueco de abajo: sin él,
// suprimir el pie del cuerpo hacía creer que la página
// terminaba vacía y el salto forzado volvía.
let fondo_repetido = pag.fragmentos_pagina
    .iter()
    .zip(pag.repetido.iter())
    .filter(|(_, r)| **r)
    .map(|(f, _)| f.y + f.tamano)
    .fold(0.0f32, f32::max);
// (v0.72, R58) Página de diagrama: muchas cajas con su
// nombre dentro (≥8 formas con texto) es una lámina — su
// contenido va anclado y el flujo no reproduce su altura,
// así que sin salto la sección siguiente se encimaba con
// el diagrama al repaginar. Cada página del PDF cierra con
// salto, como una diapositiva.
let pagina_diagrama = es_pagina_diagrama_bloques(&pag.bloques_pagina);
let salto_necesario = ctx.config.modo != ModoSalida::Fiel
    || pagina_diagrama
    || salto_pagina_necesario(
        &pag.bloques_pagina,
        pagina.alto_efectivo(),
        estado.doc.margenes.2,
        fondo_repetido,
    );
if std::env::var_os("NWISH_DEBUG_CAJAS").is_some() {
    for (b, _) in &pag.bloques_pagina {
        if let Bloque::CuadroTexto { x_pt, y_pt, parrafos, ancla_parrafo, .. } = b {
            let t: String = parrafos.iter().flat_map(|p| p.corridas.iter().map(|c| c.texto.as_str())).collect();
            eprintln!("[cajas] cuadro final p{}: {t:?} en {x_pt:.0},{y_pt:.0} ancla_parrafo={ancla_parrafo}", pagina.numero);
        }
    }
}
if std::env::var_os("NWISH_DEBUG_BLOQUES").is_some() {
    for (i, (b, y)) in pag.bloques_pagina.iter().enumerate() {
        let (kind, extra) = match b {
            Bloque::Parrafo { corridas, espacio_antes_pt, espacio_despues_pt, fin, paso_linea_pt, keep_next, .. } => {
                let sz = corridas.iter().map(|c| c.tamano).fold(0.0f32, f32::max);
                let t: String = corridas.iter().map(|c| c.texto.as_str()).collect();
                ("par", format!("sz={sz:.1} antes={espacio_antes_pt:.0} despues={espacio_despues_pt:.0} fin={:.0} paso={paso_linea_pt:.1} keep={keep_next} {:?}", fin.0, &t.chars().take(50).collect::<String>()))
            }
            Bloque::Espaciador { alto_pt } => ("esp", format!("alto={alto_pt:.1}")),
            Bloque::Tabla { medidas_fila, relleno_vertical_pt, .. } => ("tbl", format!("filas={} altoflujo={:.0}", medidas_fila.len(), altura_tabla_flujo(medidas_fila, *relleno_vertical_pt))),
            Bloque::Imagen { alto_pt, espacio_antes_pt, .. } => ("img", format!("alto={alto_pt:.0} antes={espacio_antes_pt:.0}")),
            Bloque::FilaImagenes { imagenes, espacio_antes_pt, .. } => ("fila", format!("n={} alto={:.0} antes={espacio_antes_pt:.0}", imagenes.len(), imagenes.iter().map(|e| e.alto_pt()).fold(0.0f32, f32::max))),
            Bloque::Forma { alto_pt, anclado, ancla_parrafo, detras, texto_dentro, espacio_antes_pt, .. } => ("forma", format!("alto={alto_pt:.0} anclado={anclado} rel={ancla_parrafo} detras={detras} texto={} antes={espacio_antes_pt:.0}", texto_dentro.len())),
            Bloque::Dibujo { alto_pt, anclado, ancla_parrafo, espacio_antes_pt, .. } => ("dibujo", format!("alto={alto_pt:.0} anclado={anclado} rel={ancla_parrafo} antes={espacio_antes_pt:.0}")),
            Bloque::ImagenAnclada { alto_pt, ancla_parrafo, detras, .. } => ("imganc", format!("alto={alto_pt:.0} rel={ancla_parrafo} detras={detras}")),
            Bloque::CuadroTexto { alto_pt, anclado, ancla_parrafo, parrafos, .. } => {
                let t: String = parrafos.iter().flat_map(|p| p.corridas.iter().map(|c| c.texto.as_str())).collect();
                ("cuadro", format!("alto={alto_pt:.0} anclado={anclado} rel={ancla_parrafo} {:?}", &t.chars().take(50).collect::<String>()))
            }
            Bloque::CambioColumnas { num, .. } => ("cols", format!("num={num}")),
            _ => ("otro", String::new()),
        };
        eprintln!("[bloques] p{} {} y={:.0} fondo={} {} {}", pagina.numero, i, y, fondo_bloque(b, *y).map(|f| format!("{f:.0}")).unwrap_or_else(|| "-".into()), kind, extra);
    }
}
// (v0.81, R110) Hueco de arranque de página: tras un salto
// forzado, el primer párrafo arranca pegado al margen
// superior aunque en el PDF su título baja 12-18 pt del
// margen (su «antes» tras salto se ignora). Se paga con un
// espaciador medido: base - 0,9×tamaño - margen. También en
// la primera página si una forma anclada precede al título
// (portada: nadie pagaba los ~170 pt hasta el título y el
// camino del «antes» inicial se corta en la forma). Guardas:
// modo fiel, fuera de diagrama/panel, hueco >5 pt, y en la
// primera página sin «antes» ya medido que lo pague.
if ctx.config.modo == ModoSalida::Fiel && !pagina_diagrama && !pagina.es_panel_impuesto {
    let mut objetivo: Option<usize> = None;
    let mut forma_previa = false;
    for (i, (b, _)) in pag.bloques_pagina.iter().enumerate() {
        match b {
            Bloque::Marcador { .. } | Bloque::CambioColumnas { .. } => continue,
            Bloque::Forma { anclado: true, .. }
            | Bloque::Dibujo { anclado: true, .. }
            | Bloque::CuadroTexto { anclado: true, .. }
            | Bloque::ImagenAnclada { .. } => {
                forma_previa = true;
                continue;
            }
            Bloque::Parrafo { corridas, .. } if !corridas.is_empty() => {
                objetivo = Some(i);
                break;
            }
            _ => break,
        }
    }
    let aplica = estado.arranque_forzado_previo || (indice_pagina == 0 && forma_previa);
    if aplica {
        if let Some(pos) = objetivo {
            let (y, tam, antes) = match &pag.bloques_pagina[pos].0 {
                Bloque::Parrafo { corridas, espacio_antes_pt, .. } => (
                    pag.bloques_pagina[pos].1,
                    corridas.iter().map(|c| c.tamano).fold(0.0f32, f32::max),
                    *espacio_antes_pt,
                ),
                _ => (0.0, 0.0, 0.0),
            };
            let hueco = y - 0.9 * tam - estado.doc.margenes.0;
            if hueco > 5.0 && !(indice_pagina == 0 && antes > 5.0) {
                if indice_pagina > 0 {
                    if let Bloque::Parrafo { espacio_antes_pt, .. } =
                        &mut pag.bloques_pagina[pos].0
                    {
                        *espacio_antes_pt = 0.0;
                    }
                }
                pag.bloques_pagina.insert(
                    pos,
                    (Bloque::Espaciador { alto_pt: hueco.min(220.0) }, y),
                );
                estado.reporte.huecos_arranque += 1;
            }
        }
    }
}
estado.doc.bloques
    .extend(std::mem::take(&mut pag.bloques_pagina).into_iter().map(|(b, _)| b));
// Comentarios de texto (v0.11): se anclan al párrafo de la
// página cuya base esté más cerca del centro del rectángulo de
// la anotación (el icono del comentario se pone junto a su
// párrafo, no encima de él).
for anot in pagina
    .anotaciones
    .iter()
    .filter(|a| a.tipo == TipoAnotacion::Texto)
{
    if anot.contenido.trim().is_empty() {
        estado.reporte.anotaciones_sin_equivalente += 1;
        estado.reporte.avisos.push(format!(
            "Página {}: un comentario vacío no se convirtió.",
            pagina.numero
        ));
        continue;
    }
    let y_centro = pagina.alto_efectivo() - (anot.y0 + anot.y1) / 2.0;
    let mejor = parrafos_pagina.iter().min_by(|(_, ya), (_, yb)| {
        (y_centro - *ya)
            .abs()
            .partial_cmp(&(y_centro - *yb).abs())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    match mejor {
        Some((pos, y_par)) => {
            if (y_centro - *y_par).abs() > 60.0 {
                estado.reporte.avisos.push(format!(
                    "Página {}: el comentario de '{}' quedó a más de 60 pt de su párrafo más cercano; se ancló a él igualmente.",
                    pagina.numero, anot.autor
                ));
            }
            estado.doc.comentarios.push(Comentario {
                autor: anot.autor.clone(),
                fecha: anot.fecha.clone(),
                texto: anot.contenido.clone(),
                bloque: base_bloques + pos,
            });
            estado.reporte.comentarios += 1;
        }
        None => {
            estado.reporte.anotaciones_sin_equivalente += 1;
            estado.reporte.avisos.push(format!(
                "Página {}: un comentario no tiene párrafo donde anclarse; no se convirtió.",
                pagina.numero
            ));
        }
    }
}

// --- Fondos de la sección ---
// La primera página de la sección (salvo la portada, que no
// cuenta: su sección lleva el encabezado vacío) fija los
// fondos de la sección.
if !(ctx.es_portada && indice_pagina == 0) && estado.fondos_seccion_actual.is_none() {
    estado.fondos_seccion_actual = Some(pag.fondos_pagina_actual.clone());
}

// --- Cambio de formato de hoja o de fondo ---
// Si la página siguiente tiene otro tamaño efectivo (orientación
// o formato distinto) o otro conjunto de fondos, la sección que
// termina aquí lleva su tamaño en un marcador; la portada no
// lleva marcador porque su sección ya se cierra en su propio
// párrafo.
if let Some(sig) = ctx.paginas.get(indice_pagina + 1) {
    let tam_actual = (pagina.ancho_efectivo(), pagina.alto_efectivo());
    let tam_sig = (sig.ancho_efectivo(), sig.alto_efectivo());
    let cambio_tamano = (tam_actual.0 - tam_sig.0).abs() > 1.0
        || (tam_actual.1 - tam_sig.1).abs() > 1.0;
    let cambio_fondo = ctx.fondos_por_pagina[indice_pagina]
        != ctx.fondos_por_pagina[indice_pagina + 1];
    // (v0.43) En modo limpio solo el cambio de tamaño rompe la
    // sección: el de fondo no, porque las secciones de fondo
    // son formato posicional que el modo limpio quita.
    let rompe_seccion = cambio_tamano
        || (cambio_fondo && ctx.config.modo == ModoSalida::Fiel);
    if rompe_seccion && !(ctx.es_portada && indice_pagina == 0) {
        estado.doc.bloques.push(Bloque::CambioSeccion {
            ancho_pt: tam_actual.0,
            alto_pt: tam_actual.1,
            // (v0.33) La sección que se cierra es de paneles
            // impuestos si la página que la cierra lo es: sus
            // márgenes son mínimos (2 pt), no los del documento.
            margenes: if pagina.es_panel_impuesto {
                Some((2.0, 2.0, 2.0, 2.0))
            } else {
                None
            },
        });
        // (v0.42) El CambioSeccion también es un cierre: su
        // página va al registro, en orden de bloques.
        estado.cierres_pagina.push((indice_pagina + 1) as u32);
        estado.doc.fondos_seccion
            .push(estado.fondos_seccion_actual.take().unwrap_or_default());
        estado.doc.secciones_pagina.push(indice_pagina as u32 + 2);
    }
}
// Salto de página al final de cada página del PDF (v0.8): el
// fin de página del PDF es un salto real del documento.
// (v0.55, REGLA 1) Solo si la página lo pide: una página que
// se llena hasta abajo con texto que fluye no fuerza una
// página nueva — el texto fluye y Word pagina solo. Antes el
// salto era incondicional y desperdiciaba el resto de la
// página cada vez que el contenido se derramaba (el Chromium
// perdía 7 páginas por esto). La decisión se tomó antes del
// extend (`salto_necesario`). No se pone tras la última
// página, ni tras la portada (su sección ya salta), ni si la
// página ya terminó en cambio de sección (que ya salta).
if salto_necesario
    && indice_pagina + 1 < ctx.paginas.len()
    && !(ctx.es_portada && indice_pagina == 0)
    && !matches!(estado.doc.bloques.last(), Some(Bloque::CambioSeccion { .. }))
{
    estado.doc.bloques.push(Bloque::SaltoPagina);
    estado.reporte.saltos_pagina += 1;
}
estado.arranque_forzado_previo = matches!(
    estado.doc.bloques.last(),
    Some(Bloque::SaltoPagina) | Some(Bloque::CambioSeccion { .. })
);
}

fn cierre_pagina_documento<'a>(
    ctx: &ContextoReconstruccion,
    estado: &mut EstadoReconstruccion,
    pag: &mut PaginaEnCurso<'a>,
    indice_pagina: usize,
    pagina: &'a crate::pdf_entrada::PaginaExtraida,
) {
    // (v0.70, R55) Continuación de columnas entre páginas: «si la
    // página anterior era a dos columnas y esta solo trae texto
    // dentro de la banda de la columna izquierda, con la misma
    // geometría, es la misma sección a dos columnas aunque la
    // derecha venga vacía». Sin esto, la última página de las
    // referencias salía a una columna a todo lo ancho y pegada
    // (refs [52]-[55]). Guardas: un solo grupo, sin tablas ni
    // cambio de columnas ya emitido, texto abundante confinado a
    // la banda izquierda y ancho de columna real.
    let mut continuacion_columnas = false;
    // Geometría de dos columnas de ESTA página: la sección se
    // detecta por región dentro de reconstruir_pagina (bloques
    // CambioColumnas num>=2), no por grupos de página; las bandas
    // se miden de los fragmentos a cada lado del centro.
    let frags_pagina: Vec<&Fragmento> = pag.grupos
        .iter()
        .flat_map(|g| g.fragmentos.iter())
        .filter(|f| !f.texto.trim().is_empty() && f.angulo == 0.0)
        .collect();
    let columnas_esta_pagina: Option<(f32, f32, f32)> = {
        let ancho = pagina.ancho_efectivo();
        let centro = ancho / 2.0;
        let hay_seccion = pag.bloques_pagina.iter().any(|(b, _)| {
            matches!(b, Bloque::CambioColumnas { num, .. } if *num >= 2)
        });
        let x1_izq = frags_pagina
            .iter()
            .filter(|f| f.x + f.ancho <= centro + 6.0)
            .map(|f| f.x + f.ancho)
            .fold(0.0f32, f32::max);
        let x0_der = frags_pagina
            .iter()
            .filter(|f| f.x >= centro - 6.0)
            .map(|f| f.x)
            .fold(f32::INFINITY, f32::min);
        if hay_seccion
            && x1_izq > 0.25 * ancho
            && x0_der < 0.75 * ancho
            && x0_der > x1_izq
        {
            Some((x1_izq, x0_der, x0_der - x1_izq))
        } else {
            None
        }
    };
    if let Some((x1_izq, _x0_der, espacio)) = estado.columnas_pagina_previa {
        let ancho = pagina.ancho_efectivo();
        let frags: &Vec<&Fragmento> = &frags_pagina;
        let x_min = frags.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
        let x_max = frags
            .iter()
            .map(|f| f.x + f.ancho)
            .fold(0.0f32, f32::max);
        let n_parrafos = pag.bloques_pagina
            .iter()
            .filter(|(b, _)| matches!(b, Bloque::Parrafo { .. }))
            .count();
        let sin_tabla_ni_cambio = !pag.bloques_pagina.iter().any(|(b, _)| {
            matches!(
                b,
                Bloque::Tabla { .. } | Bloque::CambioColumnas { .. }
            )
        });
        if pag.grupos.len() == 1
            && !pag.diapositiva
            && frags.len() >= 40
            && n_parrafos >= 3
            && sin_tabla_ni_cambio
            && x_max <= x1_izq + 6.0
            && x_min >= estado.doc.margenes.3 - 12.0
            && x_max - x_min >= 0.30 * ancho
            && x_max - x_min <= 0.55 * ancho
        {
            if let (Some(primero), Some(ultimo)) = (
                pag.bloques_pagina
                    .iter()
                    .position(|(b, _)| matches!(b, Bloque::Parrafo { .. })),
                pag.bloques_pagina
                    .iter()
                    .rposition(|(b, _)| matches!(b, Bloque::Parrafo { .. })),
            ) {
                let y_abre = pag.bloques_pagina[primero].1 - 0.5;
                let y_cierra = pag.bloques_pagina[ultimo].1 + 0.5;
                pag.bloques_pagina.insert(
                    primero,
                    (
                        Bloque::CambioColumnas {
                            num: 2,
                            espacio_pt: espacio,
                            ancho_pt: ancho,
                            alto_pt: pagina.alto_efectivo(),
                            minimo: false,
                        },
                        y_abre,
                    ),
                );
                pag.bloques_pagina.insert(
                    ultimo + 2,
                    (
                        Bloque::CambioColumnas {
                            num: 1,
                            espacio_pt: 18.0,
                            ancho_pt: ancho,
                            alto_pt: pagina.alto_efectivo(),
                            minimo: false,
                        },
                        y_cierra,
                    ),
                );
                continuacion_columnas = true;
                estado.reporte.columnas_texto += 1;
            }
        }
    }
    // Estado para la página siguiente: la geometría de esta si
    // fue a dos columnas; si fue continuación, se conserva (puede
    // seguir otra); en cualquier otro caso se olvida.
    if columnas_esta_pagina.is_some() {
        estado.columnas_pagina_previa = columnas_esta_pagina;
    } else if !continuacion_columnas {
        estado.columnas_pagina_previa = None;
    }
    volcar_pagina_documento(ctx, estado, pag, indice_pagina, pagina);
}

fn procesar_pagina_documento<'a>(
    ctx: &ContextoReconstruccion,
    estado: &mut EstadoReconstruccion,
    indice_pagina: usize,
    pagina: &crate::pdf_entrada::PaginaExtraida,
) {
    // (v0.97, R152) Página en curso: lo que las fases de la página
    // se pasan entre sí (antes variables sueltas del bucle).
    let mut pag = PaginaEnCurso {
        fondos_pagina_actual: Vec::new(),
        imagenes_contenido: Vec::new(),
        imagenes_fondo_pagina: Vec::new(),
        fragmentos_pagina: Vec::new(),
        repetido: Vec::new(),
        pie: Vec::new(),
        cuerpo: Vec::new(),
        rotados: Vec::new(),
        notas_sin_referencia: Vec::new(),
        dibujos_usados: std::collections::HashSet::new(),
        cuadros_texto: Vec::new(),
        bandas_pagina: Vec::new(),
        grupos: Vec::new(),
        bloques_pagina: Vec::new(),
        imagenes_usadas: HashSet::new(),
        diapositiva: false,
        bordes_imagen: Vec::new(),
        cajas_fondo: Vec::new(),
        cajas_tarjeta_pagina: Vec::new(),
    };
    clasificar_imagenes_pagina(ctx, estado, &mut pag, indice_pagina, pagina);

    repartir_fragmentos_pagina(ctx, estado, &mut pag, indice_pagina, pagina);

    notas_al_pie_pagina(ctx, estado, &mut pag, indice_pagina, pagina);

    cuadros_texto_pagina(ctx, estado, &mut pag, indice_pagina, pagina);

    grupos_columnas_pagina(ctx, estado, &mut pag, indice_pagina, pagina);

    restos_pagina(ctx, estado, &mut pag, indice_pagina, pagina);
    postpases_pagina(ctx, estado, &mut pag, indice_pagina, pagina);
    cierre_pagina_documento(ctx, estado, &mut pag, indice_pagina, pagina);
}

/// (v0.97, R152) Cierre de la reconstrucción: recuentos, medidas
/// globales (interlineado, relleno de celda, márgenes, espaciados),
/// avisos, pie repetido y folios medidos. Extraído verbatim de
/// `reconstruir`.
/// (v0.97, R152) Recuentos finales sobre el documento completo (párrafos, títulos, listas, notas, enlaces, celdas combinadas).
/// Extraído verbatim de `cerrar_reconstruccion`.
fn recuentos_finales_reconstruccion(
    _ctx: &ContextoReconstruccion,
    estado: &mut EstadoReconstruccion,
) {
// Recuentos finales sobre el documento completo.
estado.reporte.parrafos = estado.doc
    .bloques
    .iter()
    .filter(|b| matches!(b, Bloque::Parrafo { .. }))
    .count();
estado.reporte.titulos = estado.doc
    .bloques
    .iter()
    .filter(|b| matches!(b, Bloque::Parrafo { estilo, .. } if *estilo != Estilo::Normal))
    .count();
// Títulos por rol de estructura (v0.14), por nivel.
estado.reporte.titulos_rol_h1 = estado.doc
    .bloques
    .iter()
    .filter(|b| {
        matches!(b, Bloque::Parrafo { estilo: Estilo::Titulo1, titulo_por_rol: true, .. })
    })
    .count();
estado.reporte.titulos_rol_h2 = estado.doc
    .bloques
    .iter()
    .filter(|b| {
        matches!(b, Bloque::Parrafo { estilo: Estilo::Titulo2, titulo_por_rol: true, .. })
    })
    .count();
estado.reporte.titulos_rol_h3 = estado.doc
    .bloques
    .iter()
    .filter(|b| {
        matches!(b, Bloque::Parrafo { estilo: Estilo::Titulo3, titulo_por_rol: true, .. })
    })
    .count();
estado.reporte.listas = estado.doc
    .bloques
    .iter()
    .filter(|b| matches!(b, Bloque::Parrafo { lista: Some(_), .. }))
    .count();
estado.reporte.notas_pie = estado.doc.notas_pie.len();
// Superíndices y subíndices (v0.11): se cuentan en párrafos,
// celdas y notas al pie.
{
    let mut sup = 0usize;
    let mut sub = 0usize;
    let mut contar = |corridas: &[Corrida]| {
        for c in corridas {
            match c.vert_align {
                VertAlign::Super => sup += 1,
                VertAlign::Sub => sub += 1,
                VertAlign::Ninguno => {}
            }
        }
    };
    for b in &estado.doc.bloques {
        match b {
            Bloque::Parrafo { corridas, .. } => contar(corridas),
            Bloque::Tabla {
                encabezado, filas, ..
            } => {
                for cel in encabezado.iter().flatten().chain(filas.iter().flatten()) {
                    for linea in &cel.lineas {
                        contar(linea);
                    }
                }
            }
            _ => {}
        }
    }
    for nota in &estado.doc.notas_pie {
        contar(nota);
    }
    estado.reporte.superindices = sup;
    estado.reporte.subindices = sub;
}
estado.reporte.hipervinculos = {
    let mut uris: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut internos: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut recoge = |corridas: &[Corrida]| {
        for c in corridas {
            if let Some(u) = &c.enlace {
                uris.insert(u.clone());
            }
            if let Some(m) = &c.enlace_interno {
                internos.insert(m.clone());
            }
        }
    };
    for b in &estado.doc.bloques {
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
    for nota in &estado.doc.notas_pie {
        recoge(nota);
    }
    estado.reporte.enlaces_internos = internos.len();
    uris.len()
};
estado.reporte.celdas_combinadas = estado.doc
    .bloques
    .iter()
    .flat_map(|b| match b {
        Bloque::Tabla { encabezado, filas, .. } => encabezado
            .iter()
            .flatten()
            .chain(filas.iter().flatten())
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    })
    .filter(|c| c.grid_span > 1 || c.v_merge != VMerge::Ninguno)
    .count();
}

/// (v0.97, R152) Medidas globales: interlineado de celdas y del cuerpo, relleno vertical, márgenes laterales y espaciados.
/// Extraído verbatim de `cerrar_reconstruccion`.
fn medidas_globales_reconstruccion(
    ctx: &ContextoReconstruccion,
    estado: &mut EstadoReconstruccion,
) {
// Interlineado medido en las celdas: mediana de hueco / (1.2 × tamaño).
// El sencillo de Word es ~1.2 × tamaño de fuente, así que el múltiplo
// queda en 1.0 cuando el PDF usa el sencillo, y mayor cuando el PDF
// respira más entre líneas. Se limita a [1.0, 2.0]; sin muestras, 0.0.
let mut multiplos: Vec<f32> = estado.muestras_interlineado
    .iter()
    .map(|(hueco, tam)| hueco / (1.2 * tam.max(6.0)))
    .filter(|m| (0.8..=2.5).contains(m))
    .collect();
multiplos.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
if let Some(med) = multiplos.get(multiplos.len() / 2) {
    estado.doc.interlineado_celdas = med.clamp(1.0, 2.0);
}
// Relleno vertical de celda medido por tabla (v0.7): el paso entre
// las primeras baselines de dos filas seguidas es la altura de la
// fila (renglones × (línea + antes + después) + relleno arriba +
// abajo). El relleno es la mediana de ese resto por tabla; nunca se
// inventa: si el medido es ~0 la celda no lleva relleno vertical
// (el 40/40 dxa fijo de antes hacía cada fila ~5 pt más alta que
// en el original). La altura de línea y el antes/después son los
// que el escritor va a escribir (misma rama que en `xml_celda`:
// múltiplo 1.0 y 1 pt + 1 pt si el medido es cercano al sencillo;
// si no, el múltiplo medido sin antes ni después).
{
    let mult = if estado.doc.interlineado_celdas > 0.0 {
        estado.doc.interlineado_celdas
    } else {
        1.0
    };
    let (mult_ef, antes_despues) = if mult <= 1.12 {
        (1.0, 2.0)
    } else {
        (mult, 0.0)
    };
    for bloque in &mut estado.doc.bloques {
        if let Bloque::Tabla {
            medidas_fila,
            relleno_vertical_pt,
            ..
        } = bloque
        {
            let mut restos: Vec<f32> = Vec::new();
            for w in medidas_fila.windows(2) {
                let (y0, n0, t0) = w[0];
                let (y1, _, _) = w[1];
                let paso = y1 - y0;
                if paso <= 0.0 || paso > 200.0 {
                    continue;
                }
                restos.push(paso - n0 as f32 * (mult_ef * 1.2 * t0 + antes_despues));
            }
            restos.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let med = restos.get(restos.len() / 2).copied().unwrap_or(0.0);
            *relleno_vertical_pt = med.clamp(0.0, 12.0);
        }
    }
}
// Después de párrafo antes de una tabla (v0.7): `despues_de` restó
// 1.0 pt fijo por el margen superior de celda, pero el relleno
// medido de la tabla es otro (0 pt en el reporte de
// calificaciones, ~3.6 pt en el simposio). Se corrige con el
// relleno medido: después = medido + 1.0 - relleno/2. Solo para
// párrafos normales: en los títulos la fórmula ya es correcta
// (el título del reporte da 8.0 en los dos PDF y la corrección lo
// subiría a 9.0), porque su geometría de línea compensa ese 1.0.
{
    let n = estado.doc.bloques.len();
    for i in 0..n.saturating_sub(1) {
        let top_pad = match &estado.doc.bloques[i + 1] {
            Bloque::Tabla {
                relleno_vertical_pt, ..
            } => Some(*relleno_vertical_pt / 2.0),
            _ => None,
        };
        if let Some(top_pad) = top_pad {
            if let Bloque::Parrafo {
                estilo,
                espacio_despues_pt,
                ..
            } = &mut estado.doc.bloques[i]
            {
                if *estilo == Estilo::Normal && *espacio_despues_pt >= 0.0 {
                    *espacio_despues_pt =
                        redondear_espaciado(*espacio_despues_pt + 1.0 - top_pad);
                }
            }
        }
    }
}
// Márgenes laterales con tabla desbordada (v0.7): si una tabla
// centrada es más ancha que el área de texto (Word la centra en
// la página: empieza en (612-ancho)/2) y `medir_margenes` se creyó
// su extensión, los márgenes salen demasiado pequeños. Una tabla
// de firmas (sin bordes, 1 fila, 2 columnas iguales) abarca todo
// el ancho útil: su ancho es el del área de texto. Si el área
// inferida es más ancha que ella, se corrigen los laterales a
// (página - ancho_firmas) / 2.
{
    let ancho_pagina = ctx.paginas
        .first()
        .map(|p| p.ancho_efectivo())
        .unwrap_or(612.0);
    let mut ancho_firmas: f32 = 0.0;
    for bloque in &estado.doc.bloques {
        if let Bloque::Tabla {
            anchos_pt,
            filas,
            con_bordes,
            ..
        } = bloque
        {
            if !*con_bordes
                && filas.len() == 1
                && anchos_pt.len() == 2
                && (anchos_pt[0] - anchos_pt[1]).abs() <= 2.0
            {
                ancho_firmas = ancho_firmas.max(anchos_pt[0] + anchos_pt[1]);
            }
        }
    }
    let ancho_texto = ancho_pagina - estado.doc.margenes.3 - estado.doc.margenes.1;
    if ancho_firmas > 0.7 * ancho_pagina && ancho_texto > ancho_firmas + 10.0 {
        let m = ((ancho_pagina - ancho_firmas) / 2.0 * 2.0).round() / 2.0;
        estado.doc.margenes.1 = m;
        estado.doc.margenes.3 = m;
    }
}
// Interlineado y espaciado del cuerpo, medidos del PDF (v0.4): el
// paso entre baselines de un mismo párrafo y el hueco entre
// párrafos. Sin ellos el .docx salía más compacto que el original
// (el sintético horizontal pasaba de 3 páginas a 2) porque el
// estilo Normal escribía siempre 6 pt después y el sencillo.
fn mediana(mut v: Vec<f32>) -> Option<f32> {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v.get(v.len() / 2).copied()
}
let razones_paso: Vec<f32> = estado.muestras_paso
    .iter()
    .map(|(paso, tam)| paso / tam.max(6.0))
    .filter(|r| (1.0..=2.0).contains(r))
    .collect();
if let Some(r) = mediana(razones_paso) {
    estado.doc.paso_cuerpo = r.clamp(1.0, 2.0);
}
if let Some(t) = mediana(estado.muestras_paso.iter().map(|(_, tam)| *tam).collect()) {
    estado.doc.tamano_cuerpo_pt = t;
}
estado.doc.despues_cuerpo_pt = -1.0;
estado.doc.despues_lista_pt = -1.0;
if estado.doc.paso_cuerpo > 0.0 {
    let despues: Vec<f32> = estado.muestras_despues
        .iter()
        .map(|(hueco, tam)| hueco - estado.doc.paso_cuerpo * tam.max(6.0))
        .filter(|d| (0.0..=30.0).contains(d))
        .collect();
    if let Some(d) = mediana(despues) {
        estado.doc.despues_cuerpo_pt = redondear_espaciado(d);
    }
    let despues_lista: Vec<f32> = estado.muestras_despues_lista
        .iter()
        .map(|(hueco, tam)| hueco - estado.doc.paso_cuerpo * tam.max(6.0))
        .filter(|d| (0.0..=30.0).contains(d))
        .collect();
    if let Some(d) = mediana(despues_lista) {
        estado.doc.despues_lista_pt = redondear_espaciado(d);
    }
}
// Espacio antes del título que abre el documento (sin portada): se
// mide de su primera base en el PDF (margen superior que escribe el
// .docx, 72 pt, + antes + ascendente ~ el tamaño). En LibreOffice el
// "antes" se aplica al inicio del documento pero se ignora tras un
// salto de página o de sección, así que solo se escribe aquí.
if std::env::var_os("NWISH_DEBUG_PRIMERA").is_some() {
    eprintln!(
        "[primera] portada={} info={:?} margen_top={:.1} bloques={:?}",
        ctx.es_portada,
        estado.primera_info,
        estado.doc.margenes.0,
        estado.doc.bloques
            .iter()
            .take(6)
            .map(|b| std::mem::discriminant(b))
            .collect::<Vec<_>>()
    );
}
if !ctx.es_portada {
    // El primer párrafo con texto puede no ser el primer bloque
    // (marcadores de destino delante: demo trae cinco). Se
    // busca entre los primeros bloques, sin cruzar un salto de
    // página ni un espaciador ya medido que coloque el texto.
    let mut objetivo: Option<usize> = None;
    for (i, b) in estado.doc.bloques.iter().take(12).enumerate() {
        match b {
            Bloque::Marcador { .. } => continue,
            Bloque::Parrafo { corridas, .. } if !corridas.is_empty() => {
                objetivo = Some(i);
                break;
            }
            _ => break,
        }
    }
    if let Some(Bloque::Parrafo {
        espacio_antes_pt, ..
    }) = objetivo.and_then(|i| estado.doc.bloques.get_mut(i))
    {
        if let Some((y, tam)) = estado.primera_info {
            // (v0.77, R80) Contra el margen superior MEDIDO,
            // no contra 72 pt fijos: con margen de 51 pt el
            // título inicial del demo quedaba 12 pt arriba y
            // todo el flujo de la página con él (en sitio
            // 13/685; con el antes medido, 232/685). La base
            // cae a ~0,9×tamaño bajo la parte superior del
            // párrafo. Tope amplio: una portada de título
            // puede bajar 60+ pt del margen (pesado).
            let antes = (y - 0.9 * tam - estado.doc.margenes.0).clamp(0.0, 160.0);
            if antes > *espacio_antes_pt {
                *espacio_antes_pt = antes;
            }
        }
    }
}
// Párrafo vacío final tras una tabla: Word siempre deja un párrafo
// después de una tabla al final del documento (el cuerpo no puede
// terminar en tabla). Si el último bloque es una tabla, se añade el
// párrafo vacío que el original trae y que el PDF no muestra (no hay
// texto tras la tabla, así que no se puede medir: se sintetiza).
if matches!(estado.doc.bloques.last(), Some(Bloque::Tabla { .. })) {
    estado.doc.bloques.push(Bloque::Parrafo {
        corridas: Vec::new(),
        estilo: Estilo::Normal,
        lista: None,
        espacio_despues_pt: -1.0,
        espacio_antes_pt: 0.0,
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
    });
}
}

/// (v0.97, R152) Avisos finales, número de página del pie como campo
/// PAGE, encabezado/pie repetidos y folios impresos medidos.
/// Extraído verbatim de `cerrar_reconstruccion`.
fn avisos_pie_folios_reconstruccion(
    ctx: &mut ContextoReconstruccion,
    estado: &mut EstadoReconstruccion,
) {
// Aviso de degradados: Word no admite degradados como fondo; el
// motor los aproximó con su color dominante.
if estado.reporte.degradados > 0 {
    estado.reporte.avisos.push(format!(
        "{} degradado(s) aproximado(s) con su color dominante como sombreado (Word no admite degradados como fondo).",
        estado.reporte.degradados
    ));
}
// (v0.43, punto 6b) Las tarjetas de degradado (caja de color
// detrás de un texto en una diapositiva) salieron como forma
// anclada detrás, no como sombreado: se avisa aparte para que
// el recuento de degradados no se lea como sombreado.
if estado.reporte.tarjetas_degradado > 0 {
    estado.reporte.avisos.push(format!(
        "{} tarjeta(s) de degradado emitida(s) como forma detrás del texto (caja de color medida, no sombreado de párrafo).",
        estado.reporte.tarjetas_degradado
    ));
}
// (v0.46, WF) Tarjetas de rectángulo sólido: como las de
// degradado, pero para `Relleno`s.
if estado.reporte.tarjetas_relleno > 0 {
    estado.reporte.avisos.push(format!(
        "{} tarjeta(s) de rectángulo sólido emitida(s) como forma detrás del texto (caja de color medida, no sombreado de párrafo).",
        estado.reporte.tarjetas_relleno
    ));
}
// (v0.47, WC) Panel impuesto: sangrías izquierdas medidas
// (ver `ajustar_pagina_panel`).
if estado.reporte.sangrias_panel > 0 {
    estado.reporte.avisos.push(format!(
        "Panel impuesto: {} párrafo(s) con sangría izquierda medida (borde izquierdo del PDF).",
        estado.reporte.sangrias_panel
    ));
}
// Número de página del pie como campo PAGE (v0.11, ítem 7): el pie
// repetido del PDF se resuelve por mayoría (el valor que más
// páginas traen) y se escribe como campo, no como texto fijo.
if !estado.pie_numeros.is_empty() {
    let mut conteo: Vec<((String, String, String), usize)> = Vec::new();
    for (_, pn) in &estado.pie_numeros {
        if let Some(e) = conteo.iter_mut().find(|(v, _)| v == pn) {
            e.1 += 1;
        } else {
            conteo.push((pn.clone(), 1));
        }
    }
    if let Some((ganador, _)) = conteo.into_iter().max_by_key(|(_, n)| *n) {
        estado.doc.pie_numero = Some(ganador);
        estado.reporte.pie_numero = true;
    }
    // (v0.31) ¿Alterna el folio de lado por paridad? Mayoría por
    // paridad de página del PDF: si las impares van de un lado y
    // las pares de otro (cada mayoría ≥70% de su paridad y con
    // ≥3 páginas), se escriben dos pies (impar y par) en vez de
    // uno solo. El pie por defecto pasa a ser el de las impares.
    let mayoria_paridad =
        |impar: bool| -> Option<((String, String, String), usize, usize)> {
            let mut conteo: Vec<((String, String, String), usize)> = Vec::new();
            let mut total = 0usize;
            for (pag, pn) in &estado.pie_numeros {
                if (*pag % 2 == 1) == impar {
                    total += 1;
                    if let Some(e) = conteo.iter_mut().find(|(v, _)| v == pn) {
                        e.1 += 1;
                    } else {
                        conteo.push((pn.clone(), 1));
                    }
                }
            }
            conteo
                .into_iter()
                .max_by_key(|(_, n)| *n)
                .map(|(v, n)| (v, n, total))
        };
    if let (Some((imp, n_imp, tot_imp)), Some((par, n_par, tot_par))) =
        (mayoria_paridad(true), mayoria_paridad(false))
    {
        if tot_imp >= 3
            && tot_par >= 3
            && n_imp * 10 >= tot_imp * 7
            && n_par * 10 >= tot_par * 7
            && imp.2 != par.2
        {
            estado.doc.pie_numero = Some(imp.clone());
            estado.doc.pie_numero_par = Some((imp, par));
        }
    }
}
// (v0.56, P0) Encabezado/pie repetidos del pre-pase: van al
// documento para que el escritor los ponga una sola vez en la
// parte header/footer, con el número como campo PAGE/NUMPAGES.
// Si el pie repetido trae el número, manda sobre `pie_numero`
// (el folio suelto ya no alimenta nada: sus fragmentos se
// suprimieron del cuerpo). `total_paginas` es la caché del campo
// NUMPAGES. `primera_sin_repetido` pide titlePg en la primera
// sección cuando algún bloque falta en la página 1.
estado.doc.total_paginas = ctx.paginas.len() as u32;
estado.doc.encabezado_repetido = std::mem::take(&mut ctx.repetidos.encabezado);
estado.doc.pie_repetido = std::mem::take(&mut ctx.repetidos.pie);
estado.doc.primera_sin_repetido = estado.doc
    .encabezado_repetido
    .iter()
    .chain(estado.doc.pie_repetido.iter())
    .any(|s| !s.en_primera);
if !estado.doc.pie_repetido.is_empty() {
    estado.reporte.encabezado_repetido = estado.doc.encabezado_repetido.len();
    estado.reporte.pie_repetido = estado.doc.pie_repetido.len();
    let detalle = estado.doc
        .pie_repetido
        .iter()
        .map(|s| format!("{} de {} páginas", s.paginas, estado.doc.total_paginas))
        .collect::<Vec<_>>()
        .join("; ");
    estado.reporte.avisos.push(format!(
        "Pie repetido en encabezado/pie único con campo PAGE ({}).",
        detalle
    ));
}
if !estado.doc.encabezado_repetido.is_empty() {
    estado.reporte.encabezado_repetido = estado.doc.encabezado_repetido.len();
    let detalle = estado.doc
        .encabezado_repetido
        .iter()
        .map(|s| format!("{} de {} páginas", s.paginas, estado.doc.total_paginas))
        .collect::<Vec<_>>()
        .join("; ");
    estado.reporte.avisos.push(format!(
        "Encabezado repetido en parte header única ({}).",
        detalle
    ));
}
// Folios impresos medidos (v0.42): un folio por página (el primero
// si una página trajera dos), ordenados por página; el desfase
// modal alimenta el pgNumType de cada sección del .docx.
{
    let mut unicos: Vec<(u32, u32)> = Vec::new();
    for (pag, folio) in std::mem::take(&mut estado.folios_medidos) {
        if !unicos.iter().any(|(p, _)| *p == pag) {
            unicos.push((pag, folio));
        }
    }
    unicos.sort_by_key(|(p, _)| *p);
    estado.doc.desfase_folio = desfase_modal_folios(&unicos);
    estado.doc.folios_medidos = unicos;
    estado.doc.cierres_pagina = std::mem::take(&mut estado.cierres_pagina);
}
}

fn cerrar_reconstruccion(
    mut ctx: ContextoReconstruccion,
    mut estado: EstadoReconstruccion,
) -> (DocumentoSalida, ReporteReconstruccion) {
    // Última sección del cuerpo (si el documento tiene fondos).
    if !estado.doc.fondos.is_empty() {
        estado.doc.fondos_seccion
            .push(estado.fondos_seccion_actual.take().unwrap_or_default());
    }

    // (v0.45, WC) Margen superior por sección por el membrete: el
    // cuerpo de cada sección empieza por debajo del borde inferior
    // pintado de su fondo de encabezado más el hueco medido (ver
    // `topes_por_membrete`). Se calcula aquí, con las secciones ya
    // cerradas, y el escritor lo aplica en cada sectPr.
    estado.doc.topes_seccion = topes_por_membrete(
        ctx.paginas,
        &estado.doc.fondos,
        &estado.doc.fondos_seccion,
        &estado.doc.secciones_pagina,
        estado.doc.margenes.0,
    );

    // (v0.43) Modo limpio: simplificación final sobre el documento
    // completo, antes de los recuentos. En modo fiel no hace nada.
    if ctx.config.modo == ModoSalida::Limpio {
        normalizar_modo_limpio(&mut estado.doc, &mut estado.cierres_pagina, &mut estado.reporte);
    }

    recuentos_finales_reconstruccion(&ctx, &mut estado);
    medidas_globales_reconstruccion(&ctx, &mut estado);
    avisos_pie_folios_reconstruccion(&mut ctx, &mut estado);
    (estado.doc, estado.reporte)
}

pub fn reconstruir(
    paginas: &[crate::pdf_entrada::PaginaExtraida],
    // Páginas destino de los enlaces internos del PDF (v0.15,
    // Paquete C): cada una abre con un Bloque::Marcador.
    destinos_paginas: &[u32],
    // Etiquetas de página (/PageLabels) del PDF (v0.18): alimentan
    // el pgNumType de cada sección del .docx.
    etiquetas_pagina: &[crate::pdf_entrada::RangoEtiqueta],
    // Índice de marcadores del PDF (v0.75, R72): cada entrada
    // deja un marcador de navegación «indice_N» al inicio de su
    // página destino. Sin índice visible inventado.
    indice_marcadores: &[(String, u32, u32)],
    config: &Config,
) -> (DocumentoSalida, ReporteReconstruccion) {
    let mut doc = DocumentoSalida::default();
    let mut reporte = ReporteReconstruccion::default();
    // (v0.33) Los márgenes se miden sobre las páginas ORIGINALES
    // (antes de partir pliegos e imposiciones): partir la portada en
    // dos paneles metía dos páginas de márgenes ~2 pt en la mediana
    // y movía el margen derecho 51→52 pt, lo que cambiaba el ancho
    // de columna y emitía ~320 dibujos más como formas (el libro
    // pasaba de 318 a 389 páginas en LO). Con las páginas originales
    // los márgenes son exactamente los de v0.32.
    let paginas_originales = paginas;
    // Pliegos (v0.32): una página doble se parte en dos verticales
    // antes de cualquier pre-pase; el resto del código solo ve las
    // mitades como páginas normales.
    let (paginas_expandidas, pliegos_partidos) = expandir_pliegos(paginas);
    // Imposiciones (v0.33): dos tapas impuestas en una franja dentro
    // de una página vertical se parten en sus dos paneles; también
    // antes de cualquier pre-pase.
    let (mut paginas_expandidas, imposiciones_partidas, texto_lomo_descartado) =
        expandir_imposiciones(&paginas_expandidas);
    // (v0.40) CropBox: la pintura se recorta a la zona visible
    // después de partir (ver recortar_cropbox).
    recortar_cropbox(&mut paginas_expandidas, config);
    let paginas = &paginas_expandidas[..];
    // (v0.56, P0) Encabezado/pie repetidos: pre-pase sobre todas las
    // páginas antes de reconstruir (ver
    // reconstruccion_encabezado_pie): el bloque que se repite en la
    // mayoría de las páginas va una sola vez a la parte header/footer
    // del Word, con el número como campo PAGE/NUMPAGES, y se suprime
    // del cuerpo de cada página (ver `marcar_repetidos` en el bucle).
    let repetidos = crate::reconstruccion_encabezado_pie::detectar_repetidos(paginas);
    reporte.pliegos_partidos = pliegos_partidos;
    reporte.imposiciones_partidas = imposiciones_partidas;
    reporte.texto_lomo_descartado = texto_lomo_descartado;
    if imposiciones_partidas > 0 {
        reporte.avisos.push(format!(
            "Se partieron {} imposición(es) en sus dos paneles; {} fragmento(s) de texto del lomo descartados (duplicados en la portada).",
            imposiciones_partidas, texto_lomo_descartado
        ));
    }
    // Números de página del pie, por página: (prefijo, sufijo,
    // alineación). Se resuelve al final por mayoría (v0.11).
    let pie_numeros: Vec<(u32, (String, String, String))> = Vec::new();
    // Folios impresos medidos (v0.42): (página del PDF 1-based, folio
    // impreso). Se recogen en el mismo bucle que los números de pie:
    // cada fragmento solo-número del pie es el folio que el libro
    // trae impreso en esa página. Al final se resuelven en
    // doc.folios_medidos y doc.desfase_folio para el pgNumType.
    let folios_medidos: Vec<(u32, u32)> = Vec::new();
    // Página de cada cierre de sección (v0.42): un valor por bloque
    // CambioColumnas o CambioSeccion, en orden de doc.bloques. Se
    // rellena al extender los bloques de cada página (y al empujar el
    // CambioSeccion): el escritor la usa para el pgNumType de la
    // sección que termina en ese cierre.
    let cierres_pagina: Vec<u32> = Vec::new();
    // Texto invisible descartado en la lectura (Tr 3-7, v0.11).
    reporte.texto_invisible = paginas.iter().map(|p| p.texto_invisible).sum();
    // Dibujos densos agrupados en racimos (v0.15, Paquete C).
    reporte.dibujos_agrupados = paginas.iter().map(|p| p.dibujos_agrupados).sum();
    reporte.racimos_dibujos = paginas.iter().map(|p| p.racimos_dibujos).sum();
    let muestras_interlineado: Vec<(f32, f32)> = Vec::new();
    // Muestras del cuerpo para medir su interlineado y su espacio
    // después (v0.4): (paso entre baselines, tamaño) y (hueco entre
    // párrafos, tamaño del que cierra).
    let muestras_paso: Vec<(f32, f32)> = Vec::new();
    let muestras_despues: Vec<(f32, f32)> = Vec::new();
    let muestras_despues_lista: Vec<(f32, f32)> = Vec::new();
    // Base y tamaño del primer párrafo emitido (para el "antes" del
    // título que abre el documento).
    let primera_info: Option<(f32, f32)> = None;
    let estado_listas = EstadoListas {
        siguiente_num_id: 2,
        ultimo_num_id_vineta: 0,
        vinetas_nivel: [None; 9],
        ..Default::default()
    };
    let medios_por_objeto: HashMap<(lopdf::ObjectId, u64), usize> = HashMap::new();
    // Medios 1×1 por color sólido de fondo (se reutilizan entre páginas).
    let medios_por_color: HashMap<(u8, u8, u8), usize> = HashMap::new();
    let siguiente_nota: usize = 2;
    // Páginas con al menos una imagen de fondo (para el reporte).
    let paginas_con_fondo: std::collections::HashSet<u32> =
        std::collections::HashSet::new();

    // Tamaño efectivo de la primera y de la última página (con /Rotate
    // aplicado): la sección de la portada y el sectPr final.
    if let Some(primera) = paginas.first() {
        doc.tamano_primera_pagina = (primera.ancho_efectivo(), primera.alto_efectivo());
    }
    if let Some(ultima) = paginas.last() {
        doc.tamano_ultima_seccion = (ultima.ancho_efectivo(), ultima.alto_efectivo());
        // (v0.33) Si el documento termina en paneles impuestos, la
        // última sección lleva márgenes mínimos.
        doc.margenes_ultima_seccion = if ultima.es_panel_impuesto {
            Some((2.0, 2.0, 2.0, 2.0))
        } else {
            None
        };
    }
    // ¿La primera página es la portada? (solo una imagen de página
    // completa, sin texto): su sección se cierra en el propio párrafo
    // de la portada, así que el primer cambio de sección se mide desde
    // la página 2.
    let es_portada = match paginas.first() {
        Some(p) => {
            p.fragmentos.is_empty()
                && p.imagenes.len() == 1
                && p.imagenes[0].ancho_pt >= 0.8 * p.ancho_efectivo()
                && p.imagenes[0].alto_pt >= 0.8 * p.alto_efectivo()
        }
        None => false,
    };
    // Etiquetas de página y primera página de cada sección del cuerpo
    // (v0.18, pgNumType): la primera sección empieza en la página 1,
    // o en la 2 si hay portada; cada CambioSeccion abre una nueva en
    // la página siguiente a la que cierra.
    doc.etiquetas_pagina = etiquetas_pagina.to_vec();
    doc.secciones_pagina = vec![if es_portada { 2 } else { 1 }];

    // Márgenes del área de texto (para el sectPr del .docx).
    doc.margenes = medir_margenes(paginas_originales, es_portada, Some(&repetidos)); // R109
    // (v0.43) Modo de salida: lo estampa reconstruir() para que el
    // escritor sepa si emite formato directo medido (Fiel) o estilos
    // de Word (Limpio).
    doc.modo = config.modo;

    // (v0.97, R152) Pre-pase: imágenes repetidas iguales.
    let repetida_igual = imagenes_repetidas_iguales(paginas);
    // (v0.97, R152) Pre-pase: fondos de cada página.
    let fondos_por_pagina = fondos_de_cada_pagina(paginas, es_portada, &repetida_igual);
    // Fondos de la sección del cuerpo que se está procesando (índices
    // en doc.fondos): se fijan con la primera página de la sección y
    // se guardan en doc.fondos_seccion al cortarla. La portada no
    // cuenta (su sección lleva el encabezado vacío de primera página).

    // Marcadores internos ya emitidos, por número de página del PDF
    // (v0.32): un pliego partido comparte número en sus dos mitades
    // y el marcador "dest_N" solo se emite una vez.
    // (v0.70, R55) Geometría de dos columnas de la página anterior
    // (borde derecho de la izquierda, borde izquierdo de la derecha,
    // hueco): una página que continúa el texto a dos columnas pero
    // solo llena la izquierda no tiene banda que detectar y salía a
    // una columna (refs [52]-[55] fuera de las columnas).
    // (v0.81, R110) ¿La página anterior cerró con salto forzado o
    // cambio de sección? Entonces esta página arranca en página
    // nueva del Word y el hueco de su primer bloque se paga con
    // espaciador (el «antes» tras salto se ignora en Word/LO).
    // (v0.97, R152) Contexto y estado de la reconstrucción: lo que
    // antes eran parámetros y variables sueltas del bucle de páginas.
    let ctx = ContextoReconstruccion {
        paginas,
        destinos_paginas,
        indice_marcadores,
        config,
        repetidos,
        repetida_igual,
        fondos_por_pagina,
        es_portada,
    };
    let mut estado = EstadoReconstruccion {
        doc,
        reporte,
        pie_numeros,
        folios_medidos,
        cierres_pagina,
        muestras_interlineado,
        muestras_paso,
        muestras_despues,
        muestras_despues_lista,
        primera_info,
        listas: estado_listas,
        medios_por_objeto,
        medios_por_color,
        siguiente_nota,
        paginas_con_fondo,
        fondos_seccion_actual: None,
        marcadores_emitidos: HashSet::new(),
        columnas_pagina_previa: None,
        arranque_forzado_previo: false,
    };
    for (indice_pagina, pagina) in ctx.paginas.iter().enumerate() {
        procesar_pagina_documento(&ctx, &mut estado, indice_pagina, pagina);
    }

    // (v0.97, R152) Cierre y medidas globales.
    cerrar_reconstruccion(ctx, estado)
}

/// Simplificación del modo limpio (v0.43): sobre el documento ya
/// reconstruido, quita lo posicional y deja un documento fluido que
/// Word pueda reeditar sin pelear con anclas ni secciones.
///
/// - Las imágenes, dibujos y formas ancladas pasan a en línea
///   (anclas_a_linea); las formas `detras` (bandas de página) se
///   eliminan (bandas_eliminadas).
/// - Se eliminan todos los CambioColumnas (columnas_eliminadas) y
///   los Espaciador (espaciadores_eliminados).
/// - Las capitulares se quitan (capitulares_eliminadas).
/// - Los cuadros de texto se desenvuelven en sus párrafos
///   (cuadros_desenvueltos); el borde y el relleno del cuadro se
///   pierden: un párrafo fluido no tiene caja.
/// - Los SaltosPagina se eliminan (saltos_eliminados), salvo el que
///   precede a un título H1 (el salto de capítulo se conserva).
/// - La sangría de tabla medida se pone a 0.
/// - Los fondos de página pasan a imagen en línea al final de su
///   sección (fondos_pagina_a_linea) y se vacían doc.fondos y
///   doc.fondos_seccion, para que el escritor no los repita en el
///   encabezado.
///
/// `cierres_pagina` se recorre en pareja con `doc.bloques`: una
/// entrada por cada bloque CambioColumnas o CambioSeccion, en el
/// mismo orden; al eliminar un CambioColumnas se elimina su entrada.
/// (Riesgo nº 1 del diseño: si se desincronizan, el pgNumType de
/// cada sección renumera desde la página equivocada.)
fn normalizar_modo_limpio(
    doc: &mut DocumentoSalida,
    cierres_pagina: &mut Vec<u32>,
    reporte: &mut ReporteReconstruccion,
) {
    let bloques = std::mem::take(&mut doc.bloques);
    let fondos_seccion = std::mem::take(&mut doc.fondos_seccion);
    let fondos = std::mem::take(&mut doc.fondos);
    let mut nuevos: Vec<Bloque> = Vec::with_capacity(bloques.len());
    let mut nuevos_cierres: Vec<u32> = Vec::with_capacity(cierres_pagina.len());
    let mut idx_cierre = 0usize;
    // Sección actual (0 = la primera): avanza tras cada
    // CambioSeccion conservado; los fondos de una sección se
    // insertan al final de su contenido, antes del cierre.
    let mut seccion = 0usize;

    // ¿El bloque `j` (saltando Marcadores) es un título H1? El
    // SaltoPagina que lo precede se conserva.
    let es_h1_tras = |bloques: &[Bloque], mut j: usize| -> bool {
        while j < bloques.len() {
            match &bloques[j] {
                Bloque::Marcador { .. } => j += 1,
                Bloque::Parrafo { estilo, .. } => return *estilo == Estilo::Titulo1,
                _ => return false,
            }
        }
        false
    };

    let mut i = 0usize;
    while i < bloques.len() {
        let b = &bloques[i];
        // Cierre de sección: su entrada en cierres_pagina avanza
        // se conserve o no el bloque (igual que el escritor).
        let es_cierre = matches!(
            b,
            Bloque::CambioColumnas { .. } | Bloque::CambioSeccion { .. }
        );
        let pagina_cierre = if es_cierre {
            let p = cierres_pagina.get(idx_cierre).copied();
            idx_cierre += 1;
            p
        } else {
            None
        };
        match b {
            // Columnas: fuera (y su entrada de cierre, también).
            Bloque::CambioColumnas { .. } => {
                reporte.columnas_eliminadas += 1;
            }
            // Cierre de sección: se conserva (el tamaño de hoja y el
            // pgNumType siguen siendo estructurales); antes de él van
            // los fondos de la sección que se cierra, como imágenes
            // en línea.
            Bloque::CambioSeccion { .. } => {
                if let Some(indices) = fondos_seccion.get(seccion) {
                    for &fi in indices {
                        if let Some(f) = fondos.get(fi) {
                            nuevos.push(Bloque::Imagen {
                                medio: f.medio,
                                ancho_pt: f.ancho_pt,
                                alto_pt: f.alto_pt,
                                descripcion: None,
                                alineacion: crate::modelo::Alineacion::Centro,
                                espacio_antes_pt: 0.0,
                                sombreado: None,
                                sangria_izquierda_pt: None,
                                sangria_derecha_pt: None,
                                keep_next: false,
                            });
                            reporte.fondos_pagina_a_linea += 1;
                        }
                    }
                }
                nuevos.push(b.clone());
                if let Some(p) = pagina_cierre {
                    nuevos_cierres.push(p);
                }
                seccion += 1;
            }
            // Espaciador medido: fuera.
            Bloque::Espaciador { .. } => {
                reporte.espaciadores_eliminados += 1;
            }
            // Salto de página: fuera, salvo antes de un H1.
            Bloque::SaltoPagina => {
                if es_h1_tras(&bloques, i + 1) {
                    nuevos.push(b.clone());
                } else {
                    reporte.saltos_eliminados += 1;
                }
            }
            // Foto anclada: a en línea, centrada.
            Bloque::ImagenAnclada {
                medio,
                ancho_pt,
                alto_pt,
                descripcion,
                keep_next,
                ..
            } => {
                nuevos.push(Bloque::Imagen {
                    medio: *medio,
                    ancho_pt: *ancho_pt,
                    alto_pt: *alto_pt,
                    descripcion: descripcion.clone(),
                    alineacion: crate::modelo::Alineacion::Centro,
                    espacio_antes_pt: 0.0,
                    sombreado: None,
                    sangria_izquierda_pt: None,
                    sangria_derecha_pt: None,
                    keep_next: *keep_next,
                });
                reporte.anclas_a_linea += 1;
            }
            // Dibujo anclado: a en línea.
            Bloque::Dibujo { anclado, .. } if *anclado => {
                let mut d = b.clone();
                if let Bloque::Dibujo {
                    anclado,
                    ancla_parrafo,
                    ..
                } = &mut d
                {
                    *anclado = false;
                    // (v0.54, REGLA 2) Sin ancla no queda ancla
                    // relativa residual: un dibujo agrupado en modo
                    // limpio vuelve a en línea con ancla_parrafo
                    // en falso, como una forma.
                    *ancla_parrafo = false;
                }
                nuevos.push(d);
                reporte.anclas_a_linea += 1;
            }
            // Forma: la banda (detras) se elimina; la anclada pasa a
            // en línea.
            Bloque::Forma { detras, anclado, .. } => {
                if *detras {
                    reporte.bandas_eliminadas += 1;
                } else {
                    let mut f = b.clone();
                    if let Bloque::Forma { anclado, .. } = &mut f {
                        *anclado = false;
                    }
                    nuevos.push(f);
                    if *anclado {
                        reporte.anclas_a_linea += 1;
                    }
                }
            }
            // Cuadro de texto: se desenvuelve en sus párrafos.
            Bloque::CuadroTexto { parrafos, .. } => {
                for p in parrafos {
                    nuevos.push(Bloque::Parrafo {
                        corridas: p.corridas.clone(),
                        estilo: p.estilo,
                        lista: p.lista,
                        espacio_antes_pt: 0.0,
                        espacio_despues_pt: -1.0,
                        centrado: p.centrado,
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
                    });
                }
                reporte.cuadros_desenvueltos += 1;
            }
            // Párrafo: sin capitular; la sangría y el espaciado
            // medidos los quita el escritor en modo limpio. Al quitar
            // la capitular, la primera corrida (la letra grande) se
            // normaliza al tamaño del resto: el tamaño vive en la
            // corrida, no en el framePr, y sin esto la letra quedaba
            // gigante en medio del texto fluido.
            Bloque::Parrafo { capitular, .. } => {
                let tenia_capitular = capitular.is_some();
                if tenia_capitular {
                    reporte.capitulares_eliminadas += 1;
                }
                let mut p = b.clone();
                if let Bloque::Parrafo {
                    capitular, corridas, ..
                } = &mut p
                {
                    *capitular = None;
                    if tenia_capitular && !corridas.is_empty() {
                        let tam_resto = corridas[1..]
                            .iter()
                            .map(|c| c.tamano)
                            .fold(0.0f32, f32::max);
                        let tam_cuerpo = if tam_resto > 0.0 {
                            tam_resto
                        } else if doc.tamano_cuerpo_pt > 0.0 {
                            doc.tamano_cuerpo_pt
                        } else {
                            10.0
                        };
                        corridas[0].tamano = tam_cuerpo;
                    }
                }
                nuevos.push(p);
            }
            // Tabla: sangría medida a 0.
            Bloque::Tabla { .. } => {
                let mut t = b.clone();
                if let Bloque::Tabla { sangria_pt, .. } = &mut t {
                    *sangria_pt = 0.0;
                }
                nuevos.push(t);
            }
            // El resto pasa tal cual.
            _ => nuevos.push(b.clone()),
        }
        i += 1;
    }
    // Fondos de la última sección (sin CambioSeccion que la cierre):
    // al final del documento, como imágenes en línea. Si
    // fondos_seccion venía vacío (una sola sección sin cortes),
    // todos los fondos son de esa sección única.
    if fondos_seccion.is_empty() {
        for f in &fondos {
            nuevos.push(Bloque::Imagen {
                medio: f.medio,
                ancho_pt: f.ancho_pt,
                alto_pt: f.alto_pt,
                descripcion: None,
                alineacion: crate::modelo::Alineacion::Centro,
                espacio_antes_pt: 0.0,
                sombreado: None,
                sangria_izquierda_pt: None,
                sangria_derecha_pt: None,
                keep_next: false,
            });
            reporte.fondos_pagina_a_linea += 1;
        }
    } else if let Some(indices) = fondos_seccion.get(seccion) {
        for &fi in indices {
            if let Some(f) = fondos.get(fi) {
                nuevos.push(Bloque::Imagen {
                    medio: f.medio,
                    ancho_pt: f.ancho_pt,
                    alto_pt: f.alto_pt,
                    descripcion: None,
                    alineacion: crate::modelo::Alineacion::Centro,
                    espacio_antes_pt: 0.0,
                    sombreado: None,
                    sangria_izquierda_pt: None,
                    sangria_derecha_pt: None,
                    keep_next: false,
                });
                reporte.fondos_pagina_a_linea += 1;
            }
        }
    }
    doc.bloques = nuevos;
    *cierres_pagina = nuevos_cierres;
    // El recuento de saltos del reporte es de saltos emitidos: los
    // eliminados no cuentan (en el Cosmos, 229 emitidos − 221
    // eliminados = 8 que quedan, todos antes de un H1).
    reporte.saltos_pagina = reporte
        .saltos_pagina
        .saturating_sub(reporte.saltos_eliminados);
    // Los fondos ya están como imágenes en línea: vaciarlos evita
    // que el escritor los repita en el encabezado. Los topes van con
    // ellos (en limpio no hay encabezados con membrete).
    doc.fondos = Vec::new();
    doc.fondos_seccion = Vec::new();
    doc.topes_seccion = Vec::new();
    // (v0.88, R136) Quien quita un fondo re-comprueba el contraste
    // al final: las bandas eliminadas, los cuadros desenvueltos, el
    // sombreado de párrafo que el escritor omite en limpio y el
    // membrete llevado a imagen en línea dejan su texto claro sobre
    // la página blanca. Sin este post-pase quedaba blanco invisible
    // (el oscurecimiento de la reconstrucción corrió cuando el
    // fondo aún existía y por eso lo conservó). En fiel no hace
    // falta: banda, cuadro, sombreado y membrete sobreviven, y el
    // texto claro se sigue leyendo sobre ellos.
    reporte.texto_claro_oscurecido += recomprobar_contraste_tras_quitar_fondos(doc);
}

/// Post-pase de contraste del modo limpio (v0.88, R136): recorre el
/// documento ya normalizado y oscurece el texto claro cuyo fondo
/// resultante no lo sostiene. El fondo resultante es:
/// - párrafo: la página blanca (su sombreado lo omite el escritor
///   en limpio, y la banda o tarjeta que lo cubría ya se eliminó;
///   los párrafos que salieron de un cuadro desenvuelto llegan aquí
///   como párrafos sin relleno ni foto);
/// - celda de tabla: su sombreado de celda, que sí sobrevive en
///   limpio (cabecera blanca sobre azul oscuro se conserva); sin
///   sombreado, la página blanca — incluida la celda de pie, cuya
///   forma de fondo era una banda eliminada;
/// - texto dentro de una forma: el relleno de la forma, que
///   sobrevive en línea; sin relleno, la página blanca;
/// - encabezado/pie repetido y notas al pie: la página blanca (el
///   membrete ya no va detrás del encabezado).
/// Devuelve cuántos párrafos, celdas, textos de forma, segmentos
/// repetidos o notas se oscurecieron.
fn recomprobar_contraste_tras_quitar_fondos(doc: &mut DocumentoSalida) -> usize {
    let mut total = 0usize;
    for b in doc.bloques.iter_mut() {
        match b {
            Bloque::Parrafo { corridas, .. } => {
                if oscurecer_corridas_sobre_fondo_resultante(corridas, None) {
                    total += 1;
                }
            }
            Bloque::Tabla {
                encabezado,
                filas,
                titulo,
                ..
            } => {
                let mut celdas: Vec<&mut Celda> = Vec::new();
                if let Some(enc) = encabezado.as_mut() {
                    celdas.extend(enc.iter_mut());
                }
                if let Some(tit) = titulo.as_mut() {
                    celdas.extend(tit.iter_mut());
                }
                for fila in filas.iter_mut() {
                    celdas.extend(fila.iter_mut());
                }
                for celda in celdas {
                    let fondo = celda.sombreado.as_deref().and_then(rgb_de_hex);
                    let mut oscurecida = false;
                    for linea in celda.lineas.iter_mut() {
                        if oscurecer_corridas_sobre_fondo_resultante(linea, fondo) {
                            oscurecida = true;
                        }
                    }
                    if oscurecida {
                        total += 1;
                    }
                }
            }
            Bloque::Forma {
                color_relleno,
                texto_dentro,
                ..
            } => {
                for p in texto_dentro.iter_mut() {
                    if oscurecer_corridas_sobre_fondo_resultante(
                        &mut p.corridas,
                        *color_relleno,
                    ) {
                        total += 1;
                    }
                }
            }
            // Un cuadro que sobreviviera a la normalización (hoy se
            // desenvuelven todos) conserva su relleno: se comprueba
            // contra él, y sin relleno contra la página blanca.
            Bloque::CuadroTexto {
                parrafos, relleno, ..
            } => {
                for p in parrafos.iter_mut() {
                    if oscurecer_corridas_sobre_fondo_resultante(&mut p.corridas, *relleno) {
                        total += 1;
                    }
                }
            }
            _ => {}
        }
    }
    for segmento in doc
        .encabezado_repetido
        .iter_mut()
        .chain(doc.pie_repetido.iter_mut())
    {
        let mut oscurecido = false;
        for parte in segmento.partes.iter_mut() {
            if let ParteRepetida::Texto(corrida) = parte {
                let mut una = std::slice::from_mut(corrida);
                if oscurecer_corridas_sobre_fondo_resultante(&mut una, None) {
                    oscurecido = true;
                }
            }
        }
        if oscurecido {
            total += 1;
        }
    }
    for nota in doc.notas_pie.iter_mut() {
        if oscurecer_corridas_sobre_fondo_resultante(nota, None) {
            total += 1;
        }
    }
    total
}
#[cfg(test)]
mod pruebas_r136_contraste_tras_quitar_fondos {
    use super::*;
    use crate::documento_logico::SegmentoRepetido;

    fn corrida(texto: &str, color: Option<(u8, u8, u8)>) -> Corrida {
        Corrida {
            texto: texto.to_string(),
            negrita: false,
            cursiva: false,
            subrayado: false,
            tachado: false,
            vert_align: VertAlign::Ninguno,
            resaltado: None,
            tamano: 12.0,
            fuente: String::new(),
            color,
            enlace: None,
            enlace_interno: None,
            nota_pie: None,
            campo_formulario: None,
            lang: None,
            espaciado_letra_pt: 0.0,
        }
    }

    fn parrafo(corridas: Vec<Corrida>, sombreado: Option<&str>) -> Bloque {
        Bloque::Parrafo {
            corridas,
            estilo: Estilo::Normal,
            lista: None,
            espacio_antes_pt: 0.0,
            espacio_despues_pt: -1.0,
            centrado: false,
            justificado: false,
            colgante_pt: 0.0,
            sangria_derecha_pt: None,
            alineacion_derecha: false,
            sombreado: sombreado.map(|s| s.to_string()),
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

    fn banda() -> Bloque {
        Bloque::Forma {
            forma: crate::pdf_entrada::FormaNativa::Rectangulo,
            x_pt: 0.0,
            y_pt: 0.0,
            ancho_pt: 612.0,
            alto_pt: 60.0,
            grosor_pt: 0.0,
            color_trazo: (0, 0, 0),
            color_relleno: Some((26, 71, 161)),
            con_trazo: false,
            anclado: true,
            detras: true,
            ancla_parrafo: false,
            rect_original: None,
            polilineas: vec![],
            espacio_antes_pt: 0.0,
            texto_dentro: Vec::new(),
            de_racimo: false,
            punteado: None,
        }
    }

    fn color_parrafo(b: &Bloque) -> Option<(u8, u8, u8)> {
        match b {
            Bloque::Parrafo { corridas, .. } => corridas[0].color,
            otro => panic!("se esperaba párrafo, hay {:?}", otro),
        }
    }

    #[test]
    fn blanco_sobre_banda_eliminada_se_oscurece_en_limpio() {
        // (v0.88, R136) El caso de la auditoría: banda azul que el
        // limpio elimina y título blanco que quedaba invisible.
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![
            banda(),
            parrafo(
                vec![corrida("Título blanco", Some((255, 255, 255)))],
                None,
            ),
            parrafo(
                vec![corrida("Gris claro", Some((217, 217, 217)))],
                None,
            ),
            parrafo(vec![corrida("Cuerpo negro", None)], None),
        ];
        let mut cierres = Vec::new();
        let mut reporte = ReporteReconstruccion::default();
        normalizar_modo_limpio(&mut doc, &mut cierres, &mut reporte);
        assert_eq!(reporte.bandas_eliminadas, 1);
        assert_eq!(color_parrafo(&doc.bloques[0]), None, "el blanco se oscurece");
        assert_eq!(color_parrafo(&doc.bloques[1]), None, "el gris claro también");
        assert_eq!(color_parrafo(&doc.bloques[2]), None);
        assert_eq!(reporte.texto_claro_oscurecido, 2);
    }

    #[test]
    fn cuadro_desenvuelto_y_sombreado_de_parrafo_se_recomprueban() {
        // Cuadro oscuro desenvuelto y párrafo con sombreado que el
        // escritor omite en limpio: su texto claro queda sobre blanco.
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![
            Bloque::CuadroTexto {
                x_pt: 72.0,
                y_pt: 100.0,
                ancho_pt: 260.0,
                alto_pt: 44.0,
                parrafos: vec![ParrafoTexto {
                    corridas: vec![corrida("Blanco en cuadro", Some((255, 255, 255)))],
                    estilo: Estilo::Normal,
                    lista: None,
                    centrado: false,
                }],
                borde: None,
                relleno: Some((38, 38, 38)),
                sobre_foto: false,
                rotacion_grados: 0.0,
                ancla_parrafo: false,
                anclado: true,
                espacio_antes_pt: 0.0,
                radio_pt: 0.0,
            },
            parrafo(
                vec![corrida("Dorado con sombreado", Some((219, 202, 134)))],
                Some("1A47A1"),
            ),
        ];
        let mut cierres = Vec::new();
        let mut reporte = ReporteReconstruccion::default();
        normalizar_modo_limpio(&mut doc, &mut cierres, &mut reporte);
        assert_eq!(color_parrafo(&doc.bloques[0]), None, "el cuadro desenvuelto");
        assert_eq!(color_parrafo(&doc.bloques[1]), None, "el sombreado omitido");
        assert_eq!(reporte.texto_claro_oscurecido, 2);
    }

    #[test]
    fn celda_con_sombreado_oscuro_conserva_el_blanco_y_sin_el_se_oscurece() {
        // El sombreado de celda sobrevive en limpio: la cabecera
        // blanca sobre azul oscuro se conserva; la celda de pie sin
        // sombreado (su fondo era la banda eliminada) se oscurece.
        let mut cabecera = Celda::vacia();
        cabecera.lineas = vec![vec![corrida("Cabecera", Some((255, 255, 255)))]];
        cabecera.sombreado = Some("17365D".to_string());
        let mut pie = Celda::vacia();
        pie.lineas = vec![vec![corrida("Figura 1. Pie", Some((255, 255, 255)))]];
        pie.es_pie = true;
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![Bloque::Tabla {
            anchos_pt: vec![200.0, 200.0],
            encabezado: None,
            filas: vec![vec![cabecera, pie]],
            con_bordes: true,
            bordes_medidos: None,
            titulo: None,
            medidas_fila: vec![],
            relleno_vertical_pt: 0.0,
            x_pt: None,
            sangria_pt: 0.0,
        }];
        let mut cierres = Vec::new();
        let mut reporte = ReporteReconstruccion::default();
        normalizar_modo_limpio(&mut doc, &mut cierres, &mut reporte);
        match &doc.bloques[0] {
            Bloque::Tabla { filas, .. } => {
                assert_eq!(
                    filas[0][0].lineas[0][0].color,
                    Some((255, 255, 255)),
                    "la cabecera sobre su sombreado se conserva"
                );
                assert_eq!(filas[0][1].lineas[0][0].color, None, "el pie se oscurece");
            }
            otro => panic!("se esperaba tabla, hay {:?}", otro),
        }
        assert_eq!(reporte.texto_claro_oscurecido, 1);
    }

    #[test]
    fn forma_con_relleno_conserva_y_sin_relleno_oscurece() {
        // Texto dentro de forma: el relleno sobrevive en línea en
        // limpio; sin relleno, el blanco queda sobre la página.
        let forma = |relleno: Option<(u8, u8, u8)>| Bloque::Forma {
            forma: crate::pdf_entrada::FormaNativa::Rectangulo,
            x_pt: 72.0,
            y_pt: 100.0,
            ancho_pt: 200.0,
            alto_pt: 40.0,
            grosor_pt: 0.0,
            color_trazo: (0, 0, 0),
            color_relleno: relleno,
            con_trazo: false,
            anclado: false,
            detras: false,
            ancla_parrafo: false,
            rect_original: None,
            polilineas: vec![],
            espacio_antes_pt: 0.0,
            texto_dentro: vec![ParrafoTexto {
                corridas: vec![corrida("Dentro", Some((255, 255, 255)))],
                estilo: Estilo::Normal,
                lista: None,
                centrado: false,
            }],
            de_racimo: false,
            punteado: None,
        };
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![forma(Some((26, 71, 161))), forma(None)];
        let mut cierres = Vec::new();
        let mut reporte = ReporteReconstruccion::default();
        normalizar_modo_limpio(&mut doc, &mut cierres, &mut reporte);
        let color_forma = |b: &Bloque| match b {
            Bloque::Forma { texto_dentro, .. } => texto_dentro[0].corridas[0].color,
            otro => panic!("se esperaba forma, hay {:?}", otro),
        };
        assert_eq!(color_forma(&doc.bloques[0]), Some((255, 255, 255)));
        assert_eq!(color_forma(&doc.bloques[1]), None);
        assert_eq!(reporte.texto_claro_oscurecido, 1);
    }

    #[test]
    fn encabezado_repetido_y_amarillo_vivo() {
        // Encabezado blanco cuyo membrete ya no va detrás: se
        // oscurece. El amarillo vivo se conserva por la guarda de
        // saturación de siempre (distingue elementos; no es blanco).
        let mut doc = DocumentoSalida::default();
        doc.bloques = vec![parrafo(
            vec![corrida("Amarillo vivo", Some((245, 233, 21)))],
            None,
        )];
        doc.encabezado_repetido = vec![SegmentoRepetido {
            partes: vec![ParteRepetida::Texto(corrida(
                "Encabezado blanco",
                Some((255, 255, 255)),
            ))],
            alineacion: "left".to_string(),
            alineacion_par: None,
            en_primera: true,
            paginas: 3,
            y_mediana: 40.0,
        }];
        let mut cierres = Vec::new();
        let mut reporte = ReporteReconstruccion::default();
        normalizar_modo_limpio(&mut doc, &mut cierres, &mut reporte);
        assert_eq!(color_parrafo(&doc.bloques[0]), Some((245, 233, 21)));
        match &doc.encabezado_repetido[0].partes[0] {
            ParteRepetida::Texto(c) => assert_eq!(c.color, None),
            otro => panic!("se esperaba texto, hay {:?}", otro),
        }
        assert_eq!(reporte.texto_claro_oscurecido, 1);
    }
}
/// (folio − página) entre los folios medidos de las primeras 20
/// páginas con folio; 0 si no hay folios medidos. En un libro los
/// folios van de 1 en 1 y el desfase es constante, salvo las páginas
/// que el PDF omite en la portada (el Cosmos: 13, 15, 17, 18... — las
/// dos primeras medidas se desvían y la moda las ignora); por eso se
/// toma la moda y no la primera medida ni la media. En empate gana
/// el desfase cuya primera aparición es anterior.
pub(crate) fn desfase_modal_folios(folios: &[(u32, u32)]) -> i32 {
    let mut conteo: Vec<(i32, usize, u32)> = Vec::new();
    for (pag, folio) in folios.iter().take(20) {
        let d = *folio as i32 - *pag as i32;
        if let Some(e) = conteo.iter_mut().find(|(v, _, _)| *v == d) {
            e.1 += 1;
        } else {
            conteo.push((d, 1, *pag));
        }
    }
    conteo
        .into_iter()
        .max_by_key(|(_, n, primera)| (*n, std::cmp::Reverse(*primera)))
        .map(|(d, _, _)| d)
        .unwrap_or(0)
}

#[cfg(test)]
mod pruebas_pagina_capitulo {
    use super::*;
    use crate::pdf_entrada::{Fragmento, PaginaExtraida};

    /// Márgenes del Cosmos (arriba, derecha, abajo, izquierda).
    fn margenes_libro() -> (f32, f32, f32, f32) {
        (53.0, 51.0, 53.0, 53.0)
    }

    fn fragmento(x: f32, y: f32, tamano: f32, ancho: f32) -> Fragmento {
        Fragmento {
            texto: String::new(),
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

    fn parrafo(estilo: Estilo, fin: (f32, f32)) -> Bloque {
        Bloque::Parrafo {
            corridas: vec![],
            estilo,
            lista: None,
            espacio_antes_pt: 12.0,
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
            fin,
            paso_linea_pt: 0.0,
            borde_inferior: None,
            linea_exacta_panel: false,
        }
    }

    #[test]
    fn capitulo_cierra_a_una_columna() {
        // Pág. 10 del Cosmos: banda azul a sangre, título sobre su
        // borde inferior y cuerpo en columna angosta (x 230..566).
        let pagina = PaginaExtraida {
            numero: 10,
            ancho_pt: 612.0,
            alto_pt: 792.0,
            rotacion: 0,
            cropbox: None,
            cropbox_descartado: None,
            cropbox_descartado_por_figura: false,
            fragmentos: vec![
                fragmento(231.3, 201.9, 28.3, 206.7),
                fragmento(230.3, 318.9, 10.3, 335.6),
                fragmento(230.3, 331.8, 10.3, 335.6),
            ],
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
        };
        let mut bloques = vec![
            (
                Bloque::Forma {
                    forma: crate::pdf_entrada::FormaNativa::Rectangulo,
                    x_pt: 0.0,
                    y_pt: -5.2,
                    ancho_pt: 612.1,
                    alto_pt: 206.8,
                    grosor_pt: 0.0,
                    color_trazo: (0, 0, 0),
                    color_relleno: Some((25, 72, 160)),
                    con_trazo: false,
                    anclado: true,
                    detras: true,
                    ancla_parrafo: false,
                    rect_original: None,
                    polilineas: vec![],
                    espacio_antes_pt: 0.0,
                    texto_dentro: Vec::new(),
                    de_racimo: false,
                punteado: None,
                },
                -5.2,
            ),
            (parrafo(Estilo::Titulo1, (201.9, 28.3)), 201.9),
            (parrafo(Estilo::Normal, (318.9, 10.3)), 318.9),
        ];
        let n = ajustar_pagina_capitulo(&mut bloques, &pagina, margenes_libro(), 1.25, 12.0, &Config::default());
        assert_eq!(n, 1);
        // El último bloque cierra la sección a 1 columna: sin él, la
        // página hereda la sección a 2 columnas de la región
        // siguiente y el título se parte.
        assert!(
            matches!(bloques.last(), Some((Bloque::CambioColumnas { num: 1, .. }, _))),
            "la página de capítulo debe cerrar a 1 columna, último bloque: {:?}",
            bloques.last().map(|(b, _)| b)
        );
        // El título lleva sangría (columna angosta) y sin espacio antes.
        if let Bloque::Parrafo {
            sangria_izquierda_pt,
            espacio_antes_pt,
            ..
        } = &bloques[2].0
        {
            assert!(sangria_izquierda_pt.is_some());
            assert_eq!(*espacio_antes_pt, 0.0);
        } else {
            panic!("el título debe seguir siendo un párrafo");
        }
    }

    #[test]
    fn sin_banda_no_hay_cierre() {
        let pagina = PaginaExtraida {
            numero: 11,
            ancho_pt: 612.0,
            alto_pt: 792.0,
            rotacion: 0,
            cropbox: None,
            cropbox_descartado: None,
            cropbox_descartado_por_figura: false,
            fragmentos: vec![fragmento(53.0, 100.0, 10.0, 300.0)],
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
        };
        let mut bloques = vec![(parrafo(Estilo::Normal, (100.0, 10.0)), 100.0)];
        let n = ajustar_pagina_capitulo(&mut bloques, &pagina, margenes_libro(), 1.25, 12.0, &Config::default());
        assert_eq!(n, 0);
        assert_eq!(bloques.len(), 1);
    }

    /// Márgenes medidos del Cosmos (los que escribe el .docx:
    /// arriba 33.5, derecha 51, abajo 33.5, izquierda 53).
    fn margenes_cosmos() -> (f32, f32, f32, f32) {
        (33.5, 51.0, 33.5, 53.0)
    }

    fn banda_capitulo() -> (Bloque, f32) {
        (
            Bloque::Forma {
                forma: crate::pdf_entrada::FormaNativa::Rectangulo,
                x_pt: 0.0,
                y_pt: -5.2,
                ancho_pt: 612.1,
                alto_pt: 206.8,
                grosor_pt: 0.0,
                color_trazo: (0, 0, 0),
                color_relleno: Some((25, 72, 160)),
                con_trazo: false,
                anclado: true,
                detras: true,
                ancla_parrafo: false,
                rect_original: None,
                polilineas: vec![],
                espacio_antes_pt: 0.0,
                texto_dentro: Vec::new(),
                de_racimo: false,
            punteado: None,
            },
            -5.2,
        )
    }

    /// Autor de capítulo de una línea (cap. 47: renglón 15.45 pt,
    /// después 30 pt): su altura en Word es 45.45 pt.
    fn autor_capitulo() -> (Bloque, f32) {
        (
            Bloque::Parrafo {
                corridas: vec![],
                estilo: Estilo::Normal,
                lista: None,
                espacio_antes_pt: 0.0,
                espacio_despues_pt: 30.0,
                centrado: false,
                justificado: false,
                colgante_pt: 0.0,
                sangria_derecha_pt: None,
                alineacion_derecha: false,
                sombreado: Some("1948A0".to_string()),
                capitular: None,
                sangria_izquierda_pt: None,
                keep_next: false,
                titulo_por_rol: false,
                fin: (85.0, 12.5),
                paso_linea_pt: 15.45,
                borde_inferior: None,
                linea_exacta_panel: false,
            },
            85.0,
        )
    }

    fn pagina_capitulo(fragmentos: Vec<Fragmento>) -> PaginaExtraida {
        PaginaExtraida {
            numero: 200,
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

    #[test]
    fn espaciador_cuenta_el_autor() {
        // Cap. 47 del Cosmos: banda, autor (45.45 pt) y título con
        // baseline 201.9. La fórmula vieja ignoraba el autor y daba
        // 129.9 pt; la nueva resta su altura y el desplazamiento LO:
        // 201.9 - 25.47 - 12 - 33.5 - 46.45 - 29 ≈ 55.5.
        let pagina = pagina_capitulo(vec![
            fragmento(230.3, 318.9, 10.3, 335.6),
            fragmento(230.3, 331.8, 10.3, 335.6),
        ]);
        let mut bloques = vec![
            banda_capitulo(),
            autor_capitulo(),
            (parrafo(Estilo::Titulo1, (201.9, 28.3)), 201.9),
            (parrafo(Estilo::Normal, (318.9, 10.3)), 318.9),
        ];
        let n = ajustar_pagina_capitulo(
            &mut bloques,
            &pagina,
            margenes_cosmos(),
            1.25,
            12.0,
            &Config::default(),
        );
        assert_eq!(n, 1);
        // El espaciador va entre el autor y el título.
        let esp = match &bloques[2].0 {
            Bloque::Espaciador { alto_pt } => *alto_pt,
            otro => panic!("se esperaba Espaciador en [2], hay {:?}", otro),
        };
        assert!(
            (esp - 55.5).abs() < 1.0,
            "espaciador con autor: {:.1} pt, se esperaban ~55.5",
            esp
        );
    }

    #[test]
    fn autor_dos_renglones_pdf_cabe_en_uno_en_word() {
        // Cap. 1 del Cosmos: el autor ocupa 2 renglones en el PDF
        // (baseline 76.9 y 91.8, paso 14.9) pero su texto (266 pt)
        // cabe en el ancho disponible de Word (331 pt), así que en
        // Word es 1 renglón: la altura es 44.9 pt, no 59.8. Contar
        // los 2 del PDF dejaba el título 18 pt por encima de la banda.
        let pagina = pagina_capitulo(vec![
            fragmento(230.3, 76.9, 12.5, 171.7),
            fragmento(241.2, 91.8, 12.5, 94.1),
            fragmento(230.3, 318.9, 10.3, 335.6),
            fragmento(230.3, 331.8, 10.3, 335.6),
        ]);
        let autor = (
            Bloque::Parrafo {
                corridas: vec![],
                estilo: Estilo::Normal,
                lista: None,
                espacio_antes_pt: 0.0,
                espacio_despues_pt: 30.0,
                centrado: false,
                justificado: false,
                colgante_pt: 0.0,
                sangria_derecha_pt: None,
                alineacion_derecha: false,
                sombreado: Some("1948A0".to_string()),
                capitular: None,
                sangria_izquierda_pt: None,
                keep_next: false,
                titulo_por_rol: false,
                fin: (91.8, 12.5),
                paso_linea_pt: 14.9,
                borde_inferior: None,
                linea_exacta_panel: false,
            },
            76.9,
        );
        let mut bloques = vec![
            banda_capitulo(),
            autor,
            (parrafo(Estilo::Titulo1, (201.9, 28.3)), 201.9),
            (parrafo(Estilo::Normal, (318.9, 10.3)), 318.9),
        ];
        let n = ajustar_pagina_capitulo(
            &mut bloques,
            &pagina,
            margenes_cosmos(),
            1.25,
            12.0,
            &Config::default(),
        );
        assert_eq!(n, 1);
        let esp = match &bloques[2].0 {
            Bloque::Espaciador { alto_pt } => *alto_pt,
            otro => panic!("se esperaba Espaciador en [2], hay {:?}", otro),
        };
        assert!(
            (esp - 56.0).abs() < 1.0,
            "espaciador autor 2->1 renglón: {:.1} pt, se esperaban ~56.0",
            esp
        );
    }

    #[test]
    fn cuerpo_ancho_tambien_lleva_espaciador() {
        // Cap. 2 del Cosmos: el cuerpo ocupa todo el ancho (x 46..557,
        // dos columnas), así que el chequeo de columna angosta falla.
        // La v0.37 devolvía 0 y el título se quedaba dentro de la
        // banda; la v0.38 inserta el espaciador igualmente (pero sin
        // sangría ni cierre a 1 columna, que son del cuerpo angosto).
        let pagina = pagina_capitulo(vec![
            fragmento(46.0, 300.0, 10.3, 200.0),
            fragmento(357.0, 300.0, 10.3, 200.0),
        ]);
        let mut bloques = vec![
            banda_capitulo(),
            autor_capitulo(),
            (parrafo(Estilo::Titulo1, (201.9, 28.3)), 201.9),
            (parrafo(Estilo::Normal, (318.9, 10.3)), 318.9),
        ];
        let n = ajustar_pagina_capitulo(
            &mut bloques,
            &pagina,
            margenes_cosmos(),
            1.25,
            12.0,
            &Config::default(),
        );
        assert_eq!(n, 1);
        let esp = match &bloques[2].0 {
            Bloque::Espaciador { alto_pt } => *alto_pt,
            otro => panic!("se esperaba Espaciador en [2], hay {:?}", otro),
        };
        assert!(
            (esp - 55.5).abs() < 1.0,
            "espaciador cuerpo ancho: {:.1} pt, se esperaban ~55.5",
            esp
        );
        // Sin sangría (no hay columna angosta) y sin cierre a 1 columna.
        if let Bloque::Parrafo {
            sangria_izquierda_pt,
            ..
        } = &bloques[3].0
        {
            assert!(sangria_izquierda_pt.is_none());
        }
        assert!(
            !matches!(bloques.last(), Some((Bloque::CambioColumnas { .. }, _))),
            "el cuerpo ancho no debe cerrar a 1 columna"
        );
    }

    /// Fragmentos de cuerpo a dos columnas (cap. 47 del Cosmos,
    /// p. 200): 10 renglones por columna, paso 13 pt, bandas
    /// [230,390] y [407,567] (hueco 17 pt), vano 117 pt. Con el folio
    /// abajo a la derecha (dentro de la banda derecha, no distorsiona
    /// nada: su x1 coincide con el borde del cuerpo).
    fn fragmentos_cuerpo_dos_columnas() -> Vec<Fragmento> {
        let mut frags = vec![fragmento(231.3, 201.9, 28.3, 206.7)];
        for k in 0..10 {
            let y = 270.0 + 13.0 * k as f32;
            frags.push(fragmento(230.3, y, 10.3, 160.0));
            frags.push(fragmento(407.1, y, 10.3, 160.0));
        }
        // Folio abajo a la derecha, dentro de la banda derecha.
        frags.push(fragmento(540.0, 760.0, 8.9, 16.0));
        frags
    }

    fn cambio_columnas(num: u32, minimo: bool) -> (Bloque, f32) {
        (
            Bloque::CambioColumnas {
                num,
                espacio_pt: 17.0,
                ancho_pt: 612.0,
                alto_pt: 792.0,
                minimo,
            },
            300.0,
        )
    }

    #[test]
    fn cuerpo_dos_columnas_se_conserva() {
        // (v0.41, punto 6) Cap. 47 del Cosmos, p. 200: el cuerpo va
        // a 2 columnas en el PDF ([230,390] y [407,567]) y el detector
        // abrió su sección {2} tras el título. El ajuste de capítulo
        // NO debe aplanarla a {1} ni ponerle la sangría de capítulo
        // a sus párrafos (los estrecharía a ~68 pt); el título sí
        // lleva su sangría y la página sigue cerrando a 1 columna.
        let pagina = pagina_capitulo(fragmentos_cuerpo_dos_columnas());
        let mut bloques = vec![
            banda_capitulo(),
            (parrafo(Estilo::Titulo1, (201.9, 28.3)), 201.9),
            cambio_columnas(2, false),
            (parrafo(Estilo::Normal, (318.9, 10.3)), 318.9),
            (parrafo(Estilo::Normal, (331.8, 10.3)), 331.8),
            cambio_columnas(1, false),
        ];
        let n = ajustar_pagina_capitulo(
            &mut bloques,
            &pagina,
            margenes_cosmos(),
            1.25,
            12.0,
            &Config::default(),
        );
        assert_eq!(n, 1);
        // El espaciador se inserta antes del título y desplaza los
        // índices +1: se localizan los bloques por patrón, no por
        // posición.
        let idx_titulo = bloques
            .iter()
            .position(|(b, _)| matches!(b, Bloque::Parrafo { estilo: Estilo::Titulo1, .. }))
            .expect("título");
        let idx_apertura = bloques
            .iter()
            .position(|(b, _)| matches!(b, Bloque::CambioColumnas { minimo: false, .. }))
            .expect("apertura de columnas");
        assert!(
            matches!(bloques[idx_apertura].0, Bloque::CambioColumnas { num: 2, .. }),
            "el {{2}} del cuerpo a dos columnas debe conservarse, hay {:?}",
            bloques[idx_apertura].0
        );
        // El título lleva sangría; los párrafos del cuerpo, no.
        if let Bloque::Parrafo {
            sangria_izquierda_pt,
            ..
        } = &bloques[idx_titulo].0
        {
            assert!(sangria_izquierda_pt.is_some(), "el título lleva sangría");
        }
        let idx_cierre = bloques
            .iter()
            .position(|(b, _)| matches!(b, Bloque::CambioColumnas { num: 1, minimo: false, .. }))
            .expect("cierre de columnas");
        for (b, _) in &bloques[idx_apertura + 1..idx_cierre] {
            if let Bloque::Parrafo {
                sangria_izquierda_pt,
                ..
            } = b
            {
                assert!(
                    sangria_izquierda_pt.is_none(),
                    "el párrafo del cuerpo a 2 columnas no lleva sangría de capítulo"
                );
            }
        }
        assert!(
            matches!(bloques.last(), Some((Bloque::CambioColumnas { num: 1, minimo: true, .. }, _))),
            "la página sigue cerrando a 1 columna, último bloque: {:?}",
            bloques.last().map(|(b, _)| b)
        );
    }

    #[test]
    fn cuerpo_una_columna_con_pie_a_la_derecha_se_aplana() {
        // Control (v0.41, punto 6): cuerpo de una sola columna
        // angosta + pie de figura a la derecha (3 líneas, vano 26 pt:
        // banda débil, no columna). El {2} que el detector abrió por
        // el pie sigue aplanándose a {1} y el cuerpo lleva su
        // sangría, como antes del punto 6.
        let mut frags = vec![fragmento(231.3, 201.9, 28.3, 206.7)];
        for k in 0..10 {
            frags.push(fragmento(230.3, 270.0 + 13.0 * k as f32, 10.3, 160.0));
        }
        for k in 0..3 {
            frags.push(fragmento(407.1, 400.0 + 13.0 * k as f32, 8.5, 150.0));
        }
        let pagina = pagina_capitulo(frags);
        let mut bloques = vec![
            banda_capitulo(),
            (parrafo(Estilo::Titulo1, (201.9, 28.3)), 201.9),
            cambio_columnas(2, false),
            (parrafo(Estilo::Normal, (318.9, 10.3)), 318.9),
            cambio_columnas(1, false),
        ];
        let n = ajustar_pagina_capitulo(
            &mut bloques,
            &pagina,
            margenes_cosmos(),
            1.25,
            12.0,
            &Config::default(),
        );
        assert_eq!(n, 1);
        // El espaciador se inserta antes del título y desplaza los
        // índices +1: se localiza la apertura por patrón.
        let idx_apertura = bloques
            .iter()
            .position(|(b, _)| matches!(b, Bloque::CambioColumnas { minimo: false, .. }))
            .expect("apertura de columnas");
        assert!(
            matches!(bloques[idx_apertura].0, Bloque::CambioColumnas { num: 1, .. }),
            "el {{2}} falso por el pie debe aplanarse a {{1}}, hay {:?}",
            bloques[idx_apertura].0
        );
        let idx_cuerpo = idx_apertura + 1;
        if let Bloque::Parrafo {
            sangria_izquierda_pt,
            ..
        } = &bloques[idx_cuerpo].0
        {
            assert!(
                sangria_izquierda_pt.is_some(),
                "el cuerpo de una columna lleva su sangría"
            );
        }
    }

    #[test]
    fn bandas_columna_cuerpo_ignora_folio_y_pies() {
        // El folio (1 baseline) no es columna; los pies (3 líneas,
        // vano 26 pt) tampoco; dos bandas de cuerpo (10 baselines,
        // vano 117 pt) sí.
        let bandas = bandas_columna_cuerpo(
            &fragmentos_cuerpo_dos_columnas()
                .iter()
                .filter(|f| f.y > 221.6 && (8.0..=14.0).contains(&f.tamano))
                .map(|f| (f.x, f.x + f.ancho, f.y))
                .collect::<Vec<_>>(),
        );
        assert_eq!(bandas.len(), 2, "dos bandas fuertes, hay {:?}", bandas);
        assert!((bandas[0].0 - 230.3).abs() < 1.0 && (bandas[0].1 - 390.3).abs() < 1.0);
        assert!((bandas[1].0 - 407.1).abs() < 1.0 && (bandas[1].1 - 567.1).abs() < 1.0);
        // Solo folio + pie: ninguna banda fuerte.
        let debiles = vec![
            (46.4, 56.7, 564.4),
            (407.1, 557.1, 400.0),
            (407.1, 557.1, 413.0),
            (407.1, 557.1, 426.0),
        ];
        assert!(
            bandas_columna_cuerpo(&debiles).is_empty(),
            "folio y pie no forman columna"
        );
    }

    #[test]
    fn sin_banda_el_borde_del_cropbox_hace_de_borde_de_banda() {
        // (v0.40) La banda de capítulo queda entera por encima del
        // CropBox y el recorte la quita: sin borde virtual, las 52
        // páginas de capítulo del Cosmos perdían el espaciador, la
        // sangría de columna angosta y el cierre a 1 columna. Con
        // CropBox (0,180,612,792) y el título con baseline 185 (a
        // menos de 12 pt del borde visible), la página se ajusta
        // igual que con banda.
        let mut pagina = pagina_capitulo(vec![
            fragmento(230.3, 318.9, 10.3, 335.6),
            fragmento(230.3, 331.8, 10.3, 335.6),
        ]);
        pagina.cropbox = Some((0.0, 180.0, 612.0, 792.0));
        let mut bloques = vec![
            (parrafo(Estilo::Titulo1, (185.0, 28.3)), 185.0),
            (parrafo(Estilo::Normal, (318.9, 10.3)), 318.9),
        ];
        let n = ajustar_pagina_capitulo(
            &mut bloques,
            &pagina,
            margenes_cosmos(),
            1.25,
            12.0,
            &Config::default(),
        );
        assert_eq!(n, 1, "con CropBox y título junto al borde, se ajusta");
        assert!(
            matches!(bloques[0].0, Bloque::Espaciador { .. }),
            "el espaciador va antes del título"
        );
    }

    #[test]
    fn sin_banda_y_sin_cropbox_no_se_ajusta() {
        // Control: sin banda y sin CropBox no hay borde virtual y la
        // página no se toca (comportamiento v0.39).
        let pagina = pagina_capitulo(vec![
            fragmento(230.3, 318.9, 10.3, 335.6),
            fragmento(230.3, 331.8, 10.3, 335.6),
        ]);
        let mut bloques = vec![
            (parrafo(Estilo::Titulo1, (185.0, 28.3)), 185.0),
            (parrafo(Estilo::Normal, (318.9, 10.3)), 318.9),
        ];
        let n = ajustar_pagina_capitulo(
            &mut bloques,
            &pagina,
            margenes_cosmos(),
            1.25,
            12.0,
            &Config::default(),
        );
        assert_eq!(n, 0, "sin banda ni CropBox no hay capítulo que ajustar");
    }

    /// Fragmento con texto (el helper `fragmento` trae texto vacío).
    fn fragmento_texto(
        texto: &str,
        x: f32,
        y: f32,
        tamano: f32,
        ancho: f32,
        negrita: bool,
    ) -> Fragmento {
        let mut f = fragmento(x, y, tamano, ancho);
        f.texto = texto.to_string();
        f.negrita = negrita;
        f
    }

    /// Rectángulo dibujado con su caja como se pintó (para probar
    /// la detección de cuadros con rectángulos recortados).
    fn dibujo_rect_pintado(
        x: f32,
        y: f32,
        ancho: f32,
        alto: f32,
        con_trazo: bool,
        pintado: Option<(f32, f32, f32, f32)>,
    ) -> crate::pdf_entrada::DibujoVectorial {
        crate::pdf_entrada::DibujoVectorial {
            x,
            y,
            ancho_pt: ancho,
            alto_pt: alto,
            color_trazo: (47, 51, 60),
            grosor_pt: 1.0,
            con_trazo,
            color_relleno: None,
            con_relleno: false,
            forma: Some(crate::pdf_entrada::FormaNativa::Rectangulo),
            polilineas: vec![],
            orden: 0,
            rect_original: pintado,
            grupo_multicolor: None,
            de_racimo: false,
        punteado: None,
        }
    }

    /// Página de capítulo del Cosmos p. 69 con su panel lateral azul:
    /// el panel pintado es (0, 73.6, 205.9, 548.8) y el CropBox lo
    /// recorta a (0, 180, 205.9, 548.8). El título (11.3 pt, y=129.7)
    /// vive entre el borde pintado y el visible.
    fn pagina_panel_azul(pintado: Option<(f32, f32, f32, f32)>) -> PaginaExtraida {
        let mut pagina = pagina_capitulo(vec![]);
        pagina.cropbox = Some((0.0, 180.0, 612.0, 792.0));
        pagina.rellenos = vec![crate::pdf_entrada::Relleno {
            x0: 0.0,
            y0: 180.0,
            x1: 205.9,
            y1: 548.8,
            color: (25, 72, 160),
            rect_original: pintado,
        }];
        pagina
    }

    /// Cuerpo de la p. 69: título + pie de figura del panel, más dos
    /// fragmentos de cuerpo ancho para que el ancho del texto no
    /// descarte el panel por ancho.
    fn cuerpo_panel_azul() -> Vec<Fragmento> {
        vec![
            fragmento_texto("Los satélites troyanos", 54.0, 129.7, 11.3, 110.0, true),
            fragmento_texto(
                "Figura 14.2. La luna castigada. Imagen de Febe,",
                31.3,
                490.5,
                7.2,
                150.0,
                false,
            ),
            fragmento_texto(
                "tomada por la nave Cassini-Huygens.",
                31.3,
                500.5,
                7.2,
                110.0,
                false,
            ),
            fragmento_texto("Fuente: ESA.", 149.3, 511.1, 7.2, 50.0, false),
            fragmento_texto("cuerpo ancho", 230.0, 300.0, 8.0, 120.0, false),
            fragmento_texto("cuerpo ancho", 500.0, 320.0, 8.0, 60.0, false),
        ]
    }

    #[test]
    fn cuadro_recortado_por_el_cropbox_conserva_el_titulo() {
        // (v0.40, corrección) Cosmos p. 69: el panel azul pintado
        // (0, 73.6, 205.9, 548.8) contiene el título «Los satélites
        // troyanos» (11.3 pt, y=129.7). Recortado a (0, 180, ...), el
        // título quedaba fuera del cuadro, caía en la tabla
        // «Curiosidades» y perdía su Heading 1. Con el rectángulo
        // pintado, el cuadro lo contiene y el título sale H1 (modal
        // del cuadro 7.2 → 11.3 ≥ 1.4×7), como en v0.39, y el cuadro
        // emitido conserva el rectángulo pintado.
        let pagina = pagina_panel_azul(Some((0.0, 73.6, 205.9, 548.8)));
        let mut cuerpo = cuerpo_panel_azul();
        let mut estado = EstadoListas::default();
        let mut reporte = ReporteReconstruccion::default();
        let cuadros = detectar_cuadros_texto(
            &mut cuerpo,
            &pagina,
            &mut HashSet::new(),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut reporte,
            &Config::default(),
        );
        assert_eq!(cuadros.len(), 1, "el panel es un cuadro de texto");
        assert!(
            !cuerpo.iter().any(|f| f.texto.contains("troyanos")),
            "el título sale del cuerpo al cuadro"
        );
        match &cuadros[0].0 {
            Bloque::CuadroTexto {
                parrafos,
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                ..
            } => {
                assert_eq!((*x_pt, *y_pt), (0.0, 73.6));
                assert!((ancho_pt - 205.9).abs() < 0.01 && (alto_pt - 475.2).abs() < 0.01);
                assert!(
                    parrafos.len() >= 2,
                    "título + pie de figura, hay {} párrafos",
                    parrafos.len()
                );
                assert_eq!(
                    parrafos[0].estilo,
                    Estilo::Titulo1,
                    "el título del cuadro es Heading 1"
                );
                assert!(
                    parrafos[0]
                        .corridas
                        .iter()
                        .any(|c| c.texto.contains("troyanos")),
                    "el primer párrafo del cuadro es el título"
                );
                assert!(
                    parrafos[1..].iter().all(|p| p.estilo == Estilo::Normal),
                    "el resto del cuadro es cuerpo"
                );
            }
            otro => panic!("se esperaba CuadroTexto, hay {:?}", otro),
        }
    }

    #[test]
    fn sin_rectangulo_pintado_el_titulo_queda_fuera_del_cuadro() {
        // Control del test anterior: con el rectángulo recortado
        // (sin rect_original) el título no entra en el cuadro — es
        // el fallo de la v0.40. (v0.43, Trabajador B) Además, el
        // rectángulo recortado solo encierra el pie (con su crédito
        // «Fuente: ESA.»), y un rectángulo que solo encierra un pie
        // no es un cuadro de texto (es el fondo de la figura): no
        // se forma cuadro y el pie también se queda en el cuerpo.
        let pagina = pagina_panel_azul(None);
        let mut cuerpo = cuerpo_panel_azul();
        let mut estado = EstadoListas::default();
        let mut reporte = ReporteReconstruccion::default();
        let cuadros = detectar_cuadros_texto(
            &mut cuerpo,
            &pagina,
            &mut HashSet::new(),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut reporte,
            &Config::default(),
        );
        assert_eq!(cuadros.len(), 0, "ni el título ni el pie forman cuadro");
        assert!(
            cuerpo.iter().any(|f| f.texto.contains("troyanos")),
            "sin rectángulo pintado el título se queda en el cuerpo"
        );
        assert!(
            cuerpo.iter().any(|f| f.texto.contains("Figura 14.2")),
            "el pie también se queda en el cuerpo"
        );
    }

    #[test]
    fn rectangulo_interior_recortado_sigue_impidiendo_el_cuadro() {
        // (v0.40, corrección) Cosmos p. 100: la caja blanca con
        // trazo (52.5, 158.7, 338.9×116.8) contiene dentro otro
        // rectángulo blanco (60.3, 170.2, 324.4×99.4) y por eso no
        // es cuadro. Recortadas ambas a y0=180, la interior ya no
        // estaba «estrictamente dentro» y la exterior pasaba a ser
        // cuadro, sacando 17 fragmentos del cuerpo y subiendo su
        // modal de 7 a 10 (el título «Cometas y vida» bajaba a H2).
        // Con las cajas pintadas, la exterior se descarta.
        let mut pagina = pagina_capitulo(vec![]);
        pagina.cropbox = Some((0.0, 180.0, 612.0, 792.0));
        pagina.dibujos = vec![
            dibujo_rect_pintado(
                52.5,
                180.0,
                338.9,
                95.4,
                true,
                Some((52.5, 158.7, 391.4, 275.5)),
            ),
            dibujo_rect_pintado(
                60.3,
                180.0,
                324.4,
                89.5,
                false,
                Some((60.3, 170.2, 384.7, 269.6)),
            ),
        ];
        let mut cuerpo = vec![
            fragmento_texto("La relación entre el hombre y los cometas", 61.4, 198.2, 7.2, 200.0, false),
            fragmento_texto("llega hasta buscar una respuesta", 61.4, 207.5, 7.2, 200.0, false),
            fragmento_texto("cuerpo ancho", 500.0, 300.0, 8.0, 60.0, false),
        ];
        let mut estado = EstadoListas::default();
        let mut reporte = ReporteReconstruccion::default();
        let cuadros = detectar_cuadros_texto(
            &mut cuerpo,
            &pagina,
            &mut HashSet::new(),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut reporte,
            &Config::default(),
        );
        assert_eq!(
            cuadros.len(),
            0,
            "la caja con rectángulo interior no es cuadro"
        );
        assert_eq!(cuerpo.len(), 3, "nada sale del cuerpo");
    }

    #[test]
    fn sin_caja_pintada_el_rectangulo_interior_no_protege() {
        // Control del test anterior: con las cajas recortadas (sin
        // rect_original) la interior ya no está estrictamente dentro
        // y la exterior sí forma cuadro (el fallo de la v0.40).
        let mut pagina = pagina_capitulo(vec![]);
        pagina.cropbox = Some((0.0, 180.0, 612.0, 792.0));
        pagina.dibujos = vec![
            dibujo_rect_pintado(52.5, 180.0, 338.9, 95.4, true, None),
            dibujo_rect_pintado(60.3, 180.0, 324.4, 89.5, false, None),
        ];
        let mut cuerpo = vec![
            fragmento_texto("La relación entre el hombre y los cometas", 61.4, 198.2, 7.2, 200.0, false),
            fragmento_texto("llega hasta buscar una respuesta", 61.4, 207.5, 7.2, 200.0, false),
            fragmento_texto("cuerpo ancho", 500.0, 300.0, 8.0, 60.0, false),
        ];
        let mut estado = EstadoListas::default();
        let mut reporte = ReporteReconstruccion::default();
        let cuadros = detectar_cuadros_texto(
            &mut cuerpo,
            &pagina,
            &mut HashSet::new(),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut reporte,
            &Config::default(),
        );
        assert_eq!(cuadros.len(), 1, "sin caja pintada sí se forma el cuadro");
    }

    #[test]
    fn rectangulo_borde_de_tabla_no_sale_como_forma() {
        // (v0.49, W5, C4) Un rectángulo de trazo que encierra una
        // rejilla dibujada (2 horizontales y 1 vertical interiores)
        // es el borde exterior de su tabla: no forma cuadro y su
        // dibujo queda marcado como usado para que no se emita
        // además como forma flotante (la boleta: el borde de
        // calificaciones y el de observaciones salían como «Forma
        // 3» y «Forma 7/77» sobre sus tablas). El texto sigue en
        // el cuerpo: la tabla se construye por regiones.
        let mut pagina = pagina_capitulo(vec![]);
        pagina.reglas_horizontales = vec![
            crate::pdf_entrada::ReglaHorizontal {
                y: 130.0,
                x0: 20.0,
                x1: 320.0,
             color: None, grosor_pt: 0.0 },
            crate::pdf_entrada::ReglaHorizontal {
                y: 160.0,
                x0: 20.0,
                x1: 320.0,
             color: None, grosor_pt: 0.0 },
        ];
        pagina.reglas_verticales = vec![crate::pdf_entrada::ReglaVertical {
            x: 170.0,
            y0: 100.0,
            y1: 200.0,
         color: None, grosor_pt: 0.0 }];
        pagina.dibujos = vec![dibujo_rect_pintado(20.0, 100.0, 300.0, 100.0, true, None)];
        let mut cuerpo = vec![
            fragmento_texto("Celda uno", 30.0, 120.0, 9.0, 60.0, false),
            fragmento_texto("Celda dos", 180.0, 120.0, 9.0, 60.0, false),
            fragmento_texto("cuerpo ancho", 500.0, 300.0, 8.0, 60.0, false),
        ];
        let mut estado = EstadoListas::default();
        let mut reporte = ReporteReconstruccion::default();
        let mut usados = HashSet::new();
        let cuadros = detectar_cuadros_texto(
            &mut cuerpo,
            &pagina,
            &mut usados,
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut reporte,
            &Config::default(),
        );
        assert_eq!(cuadros.len(), 0, "el borde de tabla no es cuadro");
        assert!(usados.contains(&0), "el borde queda marcado como usado");
        assert_eq!(cuerpo.len(), 3, "el texto sigue en el cuerpo");
    }

    #[test]
    fn panel_con_imagen_recortado_no_es_cuadro() {
        // (v0.40, corrección) Cosmos p. 191: el panel azul pintado
        // (0, 73.6, 205.9, 548.8) cubre la foto Im239, cuyo centro
        // (117.6, 142.6) cae dentro, y por eso no es cuadro. Recortado
        // a (0, 180, ...), el centro quedaba por encima del borde y
        // el panel pasaba a ser cuadro, sacando el pie «Imagen 44.3»
        // del cuerpo y metiendo el título «La Relatividad…» en una
        // tabla. Con el rectángulo pintado, el panel se descarta.
        let mut pagina = pagina_panel_azul(Some((0.0, 73.6, 205.9, 548.8)));
        pagina.imagenes = vec![crate::pdf_entrada::ImagenExtraida {
            x: 43.4,
            y: 85.1,
            ancho_pt: 148.5,
            alto_pt: 115.0,
            datos: vec![],
            formato: crate::pdf_entrada::FormatoImagen::Jpeg,
            nombre: "Im239".to_string(),
            id_objeto: (0, 0),
            orden: 0,
            mcid: None,
            descripcion: None,
            ejes_alineados: true,
            espejo_x: false,
            espejo_y: false,
            rect_original: None,
        }];
        let mut cuerpo = vec![
            fragmento_texto("Imagen 44.3. Posibilidades. Este esquema", 44.4, 216.4, 7.2, 150.0, false),
            fragmento_texto("Universo para mostrar sus tres posibles", 44.4, 227.0, 7.2, 150.0, false),
            fragmento_texto("futuros.", 44.4, 238.0, 7.2, 60.0, false),
            fragmento_texto("cuerpo ancho", 500.0, 300.0, 8.0, 60.0, false),
        ];
        let mut estado = EstadoListas::default();
        let mut reporte = ReporteReconstruccion::default();
        let cuadros = detectar_cuadros_texto(
            &mut cuerpo,
            &pagina,
            &mut HashSet::new(),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut reporte,
            &Config::default(),
        );
        assert_eq!(
            cuadros.len(),
            0,
            "el panel que cubre una foto no es cuadro"
        );
        assert_eq!(cuerpo.len(), 4, "nada sale del cuerpo");
    }

    #[test]
    fn sin_rectangulo_pintado_el_panel_con_imagen_si_es_cuadro() {
        // Control del test anterior: con el rectángulo recortado
        // (sin rect_original) el centro de la foto queda fuera y el
        // panel sí forma cuadro (el fallo de la v0.40 en p. 191).
        let mut pagina = pagina_panel_azul(None);
        pagina.imagenes = vec![crate::pdf_entrada::ImagenExtraida {
            x: 43.4,
            y: 85.1,
            ancho_pt: 148.5,
            alto_pt: 115.0,
            datos: vec![],
            formato: crate::pdf_entrada::FormatoImagen::Jpeg,
            nombre: "Im239".to_string(),
            id_objeto: (0, 0),
            orden: 0,
            mcid: None,
            descripcion: None,
            ejes_alineados: true,
            espejo_x: false,
            espejo_y: false,
            rect_original: None,
        }];
        let mut cuerpo = vec![
            fragmento_texto("Imagen 44.3. Posibilidades. Este esquema", 44.4, 216.4, 7.2, 150.0, false),
            fragmento_texto("Universo para mostrar sus tres posibles", 44.4, 227.0, 7.2, 150.0, false),
            fragmento_texto("futuros.", 44.4, 238.0, 7.2, 60.0, false),
            fragmento_texto("cuerpo ancho", 500.0, 300.0, 8.0, 60.0, false),
        ];
        let mut estado = EstadoListas::default();
        let mut reporte = ReporteReconstruccion::default();
        let cuadros = detectar_cuadros_texto(
            &mut cuerpo,
            &pagina,
            &mut HashSet::new(),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut reporte,
            &Config::default(),
        );
        assert_eq!(cuadros.len(), 1, "sin rectángulo pintado sí se forma el cuadro");
    }

    // (v0.55, REGLA 1) El salto de página solo se fuerza cuando la
    // página lo pide.
    fn tabla_de(medidas: Vec<(f32, u32, f32)>, relleno: f32) -> Bloque {
        Bloque::Tabla {
            anchos_pt: vec![100.0],
            encabezado: None,
            filas: vec![],
            con_bordes: false,
            bordes_medidos: None,
            titulo: None,
            medidas_fila: medidas,
            relleno_vertical_pt: relleno,
            x_pt: None,
            sangria_pt: 0.0,
        }
    }

    #[test]
    fn r67_pagina_diagrama_senales() {
        // Lámina clásica R58: muchas cajas con nombre.
        assert!(pagina_de_diagrama(28, 3, 32, 2, 0));
        // Diagrama con parte de los nombres fuera de su caja.
        assert!(pagina_de_diagrama(5, 6, 22, 1, 4));
        // Lámina de cadenas: 1 caja, rejilla y flechas en el flujo.
        assert!(pagina_de_diagrama(1, 8, 2, 1, 6));
        // Página de prosa con una figura: no es lámina.
        assert!(!pagina_de_diagrama(1, 26, 15, 0, 0));
        assert!(!pagina_de_diagrama(0, 5, 147, 3, 0));
        // Cadena sin rejilla ni caja: puede ser texto con flechas.
        assert!(!pagina_de_diagrama(0, 8, 2, 1, 6));
        assert!(!pagina_de_diagrama(1, 8, 2, 0, 6));
    }

    #[test]
    fn salto_no_necesario_pagina_llena_de_texto() {
        // Página A4 (842 pt) con margen abajo 7: el último párrafo
        // termina en la base 800 (fondo 803) → 32 pt vacíos abajo.
        // El texto fluye: no hay salto.
        let bloques = vec![(parrafo(Estilo::Normal, (800.0, 10.0)), 780.0)];
        assert!(!salto_pagina_necesario(&bloques, 842.0, 7.0, 0.0));
    }

    #[test]
    fn salto_necesario_pagina_corta() {
        // El último párrafo termina en la base 400 → 432 pt vacíos:
        // el autor cerró la página (fin de capítulo): sí hay salto.
        let bloques = vec![(parrafo(Estilo::Normal, (400.0, 10.0)), 380.0)];
        assert!(salto_pagina_necesario(&bloques, 842.0, 7.0, 0.0));
    }

    #[test]
    fn salto_no_necesario_pagina_llena_de_foto() {
        // Página llena de foto (anclada hasta y=830): la página está
        // llena y Word pagina solo; lo que sigue no cabe en los 5 pt
        // que quedan, así que el salto forzado sobra.
        let bloques = vec![(
            Bloque::ImagenAnclada {
                medio: 0,
                x_pt: 36.0,
                y_pt: 38.0,
                ancho_pt: 500.0,
                alto_pt: 792.0,
                descripcion: None,
                detras: false,
                ancla_parrafo: false,
                keep_next: false,
            },
            38.0,
        )];
        assert!(!salto_pagina_necesario(&bloques, 842.0, 7.0, 0.0));
    }

    #[test]
    fn salto_necesario_pagina_de_foto_corta() {
        // Foto que termina a media página (fondo 438, 397 pt vacíos):
        // el autor cerró la página; sí hay salto.
        let bloques = vec![(
            Bloque::ImagenAnclada {
                medio: 0,
                x_pt: 36.0,
                y_pt: 38.0,
                ancho_pt: 500.0,
                alto_pt: 400.0,
                descripcion: None,
                detras: false,
                ancla_parrafo: false,
                keep_next: false,
            },
            38.0,
        )];
        assert!(salto_pagina_necesario(&bloques, 842.0, 7.0, 0.0));
    }

    #[test]
    fn salto_necesario_pagina_de_tabla_llena() {
        // Página de padrón: una tabla de 60 filas de 10 pt que la
        // llena (fondo 758, solo 77 pt vacíos). El salto se conserva
        // SOLO por terminar en tabla: sin esa excepción, la regla lo
        // quitaría. Es lo que protege las 740 pp exactas del padrón.
        let bloques = vec![(tabla_de(vec![(100.0, 60, 10.0)], 0.0), 38.0)];
        assert!(salto_pagina_necesario(&bloques, 842.0, 7.0, 0.0));
    }

    fn cuadro_texto(y_pt: f32, alto_pt: f32, ancla_parrafo: bool) -> Bloque {
        Bloque::CuadroTexto {
            x_pt: 36.0,
            y_pt,
            ancho_pt: 500.0,
            alto_pt,
            parrafos: vec![],
            borde: None,
            relleno: None,
            sobre_foto: false,
            rotacion_grados: 0.0,
            ancla_parrafo,
            anclado: true,
            espacio_antes_pt: 0.0,
            radio_pt: 0.0,
        }
    }

    #[test]
    fn salto_no_necesario_pagina_llena_termina_en_cuadro_texto() {
        // (v0.55b) El caso del Chromium: la página termina en el pie
        // «Amaranto · Análisis de UI y prompt N», que es un cuadro de
        // texto hasta y=814 (fondo 814, 21 pt vacíos). La primera
        // versión de la regla pedía que el último bloque fuera un
        // párrafo y no quitó ningún salto; el cuadro cuenta igual.
        // Con ancla absoluta (y_pt es coordenada de página):
        let bloques = vec![
            (parrafo(Estilo::Normal, (700.0, 10.0)), 680.0),
            (cuadro_texto(800.0, 14.0, false), 800.0),
        ];
        assert!(!salto_pagina_necesario(&bloques, 842.0, 7.0, 0.0));
        // Con ancla a párrafo (y_pt es el dy desde su propia y, 0
        // tras el pase de anclaje: el fondo es y + dy + alto):
        let bloques = vec![
            (parrafo(Estilo::Normal, (700.0, 10.0)), 680.0),
            (cuadro_texto(0.0, 14.0, true), 800.0),
        ];
        assert!(!salto_pagina_necesario(&bloques, 842.0, 7.0, 0.0));
    }

    #[test]
    fn salto_no_necesario_pie_repetido_llena_la_pagina() {
        // (v0.56) El caso del Chromium tras detectar el pie repetido:
        // el cuerpo termina en la base 700 (fondo 710, 125 pt vacíos
        // hasta el margen) pero el pie repetido llega hasta y=814
        // (fondo_repetido 814, solo 21 pt vacíos). El pie vive en la
        // parte footer del Word, pero sigue siendo contenido de la
        // página: sin contarlo, la regla creía la página vacía abajo
        // y devolvía 10 saltos forzados (+4 páginas en LibreOffice).
        // Sin el fondo repetido, el mismo cuerpo sí pide salto.
        let bloques = vec![(parrafo(Estilo::Normal, (700.0, 10.0)), 680.0)];
        assert!(!salto_pagina_necesario(&bloques, 842.0, 7.0, 814.0));
        assert!(salto_pagina_necesario(&bloques, 842.0, 7.0, 0.0));
    }

    #[test]
    fn altura_tabla_flujo_suma_filas() {
        // 2 renglones de 10 pt + 1 renglón de 10 pt, relleno 4 pt por
        // fila: (2×12+4) + (1×12+4) = 44.
        assert_eq!(
            altura_tabla_flujo(&[(100.0, 2, 10.0), (130.0, 1, 10.0)], 4.0),
            44.0
        );
    }

    #[test]
    fn altura_bloques_anteriores_cuenta_la_tabla() {
        // (v0.55, R3) Una tabla de 2 filas de 10 pt antes del título
        // aporta su altura (28 pt con relleno 4), no 0: antes el
        // espaciador se pasaba por la altura entera de la tabla.
        let pagina = pagina_capitulo(vec![]);
        let bloques = vec![
            (tabla_de(vec![(100.0, 2, 10.0)], 4.0), 90.0),
            (parrafo(Estilo::Titulo1, (200.0, 18.0)), 190.0),
        ];
        let h = altura_bloques_anteriores(&bloques, 1, &pagina, margenes_libro(), 1.25, 5.0);
        assert_eq!(h, 28.0, "la tabla aporta 2×12+4=28 pt");
    }
}

#[cfg(test)]
mod pruebas_marco_imagen {
    use super::*;
    use crate::pdf_entrada::{DibujoVectorial, FormaNativa, FormatoImagen, ImagenExtraida};
    use crate::reconstruccion_parrafos::parrafo_de_lineas;

    fn imagen(x: f32, y: f32, ancho: f32, alto: f32) -> ImagenExtraida {
        ImagenExtraida {
            x,
            y,
            ancho_pt: ancho,
            alto_pt: alto,
            datos: vec![],
            formato: FormatoImagen::Jpeg,
            nombre: "Im0".to_string(),
            id_objeto: (1, 0),
            orden: 0,
            mcid: None,
            descripcion: None,
            ejes_alineados: true,
            espejo_x: false,
            espejo_y: false,
            rect_original: None,
        }
    }

    fn rectangulo(
        x: f32,
        y: f32,
        ancho: f32,
        alto: f32,
        con_trazo: bool,
        relleno: Option<(u8, u8, u8)>,
    ) -> DibujoVectorial {
        DibujoVectorial {
            x,
            y,
            ancho_pt: ancho,
            alto_pt: alto,
            color_trazo: (47, 51, 60),
            grosor_pt: 3.0,
            con_trazo,
            color_relleno: relleno,
            con_relleno: relleno.is_some(),
            forma: Some(FormaNativa::Rectangulo),
            polilineas: vec![],
            orden: 0,
            rect_original: None,
            grupo_multicolor: None,
            de_racimo: false,
        punteado: None,
        }
    }

    #[test]
    fn marco_con_trazo_de_una_imagen_se_descarta() {
        // Big Rip (Cosmos p190): el marco con trazo de 339×297 pt
        // contiene a su foto de 339×284 pt. Emitirlo aparte lo dejaba
        // como un marco vacío enorme en otra página, lejos de su foto.
        let dib = rectangulo(229.0, 85.0, 339.0, 297.0, true, None);
        let img = imagen(229.0, 85.0, 339.0, 284.0);
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &[img], 612.0, 0.0, &[], f32::INFINITY, &mut doc, &mut reporte, &Config::default());
        assert!(b.is_none(), "el marco de una imagen no es contenido propio");
    }

    #[test]
    fn respaldo_oscuro_de_una_imagen_se_descarta() {
        // Cosmos p191: rectángulo oscuro sólido de 149×115 pt detrás
        // de su foto de 148.5×115 pt. Salía como una losa oscura en
        // otra página (LO p338). La foto ya muestra esa zona.
        let dib = rectangulo(44.0, 85.0, 149.0, 115.0, false, Some((47, 51, 60)));
        let img = imagen(43.35, 85.0, 148.5, 115.0);
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &[img], 612.0, 0.0, &[], f32::INFINITY, &mut doc, &mut reporte, &Config::default());
        assert!(b.is_none(), "el respaldo oscuro de una imagen no es contenido propio");
    }

    #[test]
    fn rectangulo_grande_que_contiene_una_foto_se_conserva() {
        // La banda de capítulo (612×201 pt) contiene fotos pequeñas,
        // pero su área es mucho mayor que la de la foto: no es su
        // marco y debe conservarse.
        let dib = rectangulo(0.0, 0.0, 612.0, 201.0, false, Some((25, 72, 160)));
        let img = imagen(229.0, 85.0, 339.0, 284.0);
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &[img], 612.0, 0.0, &[], f32::INFINITY, &mut doc, &mut reporte, &Config::default());
        assert!(b.is_some(), "un panel grande no es el marco de una foto");
    }

    #[test]
    fn banda_recortada_por_cropbox_se_emite_con_su_altura_pintada() {
        // (v0.42, punto 8) Cap. 47 del Cosmos (PDF p200): la banda
        // azul mide 612×206.8 pt pintada (y -5.2..201.7) y el CropBox
        // (visible desde y=180) la recorta a 612×21.7 pt. La forma
        // debe emitirse con su altura pintada, no con la franja
        // visible: antes salía una franja fina de 21.7 pt.
        let mut dib = rectangulo(0.0, 180.0, 612.0, 21.7, false, Some((25, 72, 160)));
        dib.rect_original = Some((0.0, -5.2, 612.0, 201.7));
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(
            &dib, false, false, &[], 612.0, 180.0, &[], f32::INFINITY, &mut doc, &mut reporte,
            &Config::default(),
        );
        match b {
            Some(Bloque::Forma {
                y_pt,
                alto_pt,
                anclado,
                detras,
                ..
            }) => {
                assert!(anclado && detras, "la banda va anclada detrás del texto");
                assert!((y_pt - -5.2).abs() < 0.1, "y_pt={}", y_pt);
                assert!((alto_pt - 206.9).abs() < 0.2, "alto_pt={}", alto_pt);
            }
            _ => panic!("la banda recortada debe emitirse como forma"),
        }
    }

    #[test]
    fn texto_claro_sobre_banda_recortada_conserva_su_fondo() {
        // (v0.42, punto 8) Cap. 47 del Cosmos (PDF p200): el autor
        // «NARCISO BENÍTEZ» es blanco a y=83.9 sobre la banda azul
        // (pintada y -5.2..201.7, recortada por el CropBox a
        // 180..201.7). Con el rectángulo recortado el párrafo quedaba
        // sin sombreado y el post-pase lo oscurecía a negro; con el
        // pintado, lleva el azul como fondo y el blanco se lee.
        use crate::pdf_entrada::Relleno;
        let mut f = fragmento_en(230.3, 83.9, "NARCISO BENÍTEZ");
        f.tamano = 12.3;
        f.ancho = 89.4;
        f.color = Some((255, 255, 255));
        let linea = Linea {
            fragmentos: vec![f],
            x: 230.3,
            y: 83.9,
            tamano: 12.3,
            capitular: None,
        };
        let rellenos = vec![Relleno {
            x0: 0.0,
            y0: 180.0,
            x1: 612.0,
            y1: 201.7,
            color: (25, 72, 160),
            rect_original: Some((0.0, -5.2, 612.0, 201.7)),
        }];
        let b = parrafo_de_lineas(
            std::slice::from_ref(&linea),
            None,
            306.0,
            &[],
            &rellenos,
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &Config::default(),
            10.0,
        );
        if let Bloque::Parrafo {
            sombreado, corridas, ..
        } = &b
        {
            assert_eq!(
                sombreado.as_deref(),
                Some("1948A0"),
                "el autor lleva el azul de la banda como fondo"
            );
            assert_eq!(
                corridas[0].color,
                Some((255, 255, 255)),
                "el autor sigue blanco"
            );
        } else {
            panic!("parrafo_de_lineas debe devolver un párrafo");
        }
        // Y el post-pase de texto claro no lo oscurece con ese fondo.
        let mut bloques = vec![(b, 83.9)];
        let n = oscurecer_texto_claro_sin_fondo(&mut bloques, &[]);
        assert_eq!(n, 0, "el texto claro CON fondo no se oscurece");
    }

    #[test]
    fn celda_pie_blanca_conserva_su_color_sin_sombreado() {
        // (v0.47, WB-3) La tabla estelar del Cosmos: el pie «Figura
        // 23.5. ...» es texto blanco en una celda de pie (WB-1) sin
        // sombreado de celda — su fondo es la forma WA-1 recortada a
        // su tramo. El post-pase de texto claro no debe oscurecerlo
        // a negro: blanco sobre su banda azul se lee; negro sobre
        // azul, no. Una celda normal sin fondo sí se oscurece.
        use crate::documento_logico::Celda;
        use crate::lineas::{Corrida, VertAlign};
        fn celda_pie(texto: &str, es_pie: bool) -> Celda {
            let mut c = Celda::vacia();
            c.lineas = vec![vec![Corrida {
                texto: texto.to_string(),
                negrita: false,
                cursiva: false,
                subrayado: false,
                tachado: false,
                vert_align: VertAlign::Ninguno,
                resaltado: None,
                tamano: 7.0,
                fuente: String::new(),
                color: Some((255, 255, 255)),
                enlace: None,
                enlace_interno: None,
                nota_pie: None,
                campo_formulario: None,
                lang: None,
            
                espaciado_letra_pt: 0.0,
            }]];
            c.es_pie = es_pie;
            c
        }
        fn tabla_con(celda: Celda) -> Bloque {
            Bloque::Tabla {
                anchos_pt: vec![163.7],
                encabezado: None,
                filas: vec![vec![celda]],
                con_bordes: false,
                bordes_medidos: None,
                titulo: None,
                medidas_fila: vec![],
                relleno_vertical_pt: 0.0,
                x_pt: None,
                sangria_pt: 0.0,
            }
        }
        // Celda de pie: no se oscurece, el blanco se conserva.
        let mut bloques = vec![(tabla_con(celda_pie("Figura 23.5. Líneas de Fraunhofer.", true)), 279.0)];
        let n = oscurecer_texto_claro_sin_fondo(&mut bloques, &[]);
        assert_eq!(n, 0, "el pie blanco no se oscurece");
        if let Bloque::Tabla { filas, .. } = &bloques[0].0 {
            assert_eq!(
                filas[0][0].lineas[0][0].color,
                Some((255, 255, 255)),
                "el pie sigue blanco sobre su banda"
            );
        } else {
            panic!("se esperaba Tabla");
        }
        // Celda normal sin fondo: sí se oscurece a negro.
        let mut bloques = vec![(tabla_con(celda_pie("Figura 23.5. Líneas de Fraunhofer.", false)), 279.0)];
        let n = oscurecer_texto_claro_sin_fondo(&mut bloques, &[]);
        assert_eq!(n, 1, "la celda normal sin fondo sí se oscurece");
        if let Bloque::Tabla { filas, .. } = &bloques[0].0 {
            assert_eq!(
                filas[0][0].lineas[0][0].color, None,
                "la celda normal queda en negro"
            );
        } else {
            panic!("se esperaba Tabla");
        }
    }

    #[test]
    fn previa_en_region_casos_p96() {
        // (v0.47, WB-4) Geometría real del Cosmos p96: la primera
        // línea de la columna central («órbitas poco excéntricas
        // situadas a», x 228,7, y 89,6) comparte la banda de base
        // del encabezado de dos columnas (x 61,4, y 92,3; a 2,7 pt)
        // y empieza en una columna conocida: entra en la región.
        // Controles: el renglón anterior de la MISMA columna no
        // entra; uno lejano (un interlineado completo) tampoco; y
        // uno que no empieza en ninguna columna conocida, tampoco.
        fn linea(x: f32, y: f32, texto: &str) -> Linea {
            Linea {
                fragmentos: vec![fragmento_en(x, y, texto)],
                x,
                y,
                tamano: 10.0,
                capitular: None,
            }
        }
        let mut ancla = linea(61.4, 92.3, "La extraña familia helada");
        ancla
            .fragmentos
            .push(fragmento_en(403.6, 92.3, "Los límites del Sistema"));
        let columnas = [61.4, 228.7, 403.6, 470.0];
        // hueco_segmento_min_pt por defecto (10,0): los dos
        // fragmentos del ancla son dos segmentos.
        let hueco = 10.0;
        assert!(
            previa_en_region(&linea(228.7, 89.6, "órbitas poco excéntricas situadas a"), &ancla, &columnas, hueco),
            "la primera línea de la columna central entra en la región"
        );
        assert!(
            !previa_en_region(&linea(61.4, 89.6, "renglón anterior de la misma columna"), &ancla, &columnas, hueco),
            "el renglón anterior de la misma columna no entra"
        );
        assert!(
            !previa_en_region(&linea(228.7, 80.0, "línea lejana"), &ancla, &columnas, hueco),
            "una línea a un interlineado completo no entra"
        );
        assert!(
            !previa_en_region(&linea(300.0, 89.6, "fuera de columna"), &ancla, &columnas, hueco),
            "una línea que no empieza en columna conocida no entra"
        );
        // (v0.47, WB-4b) Cosmos p119: la previa empieza en la
        // columna derecha, pero el ancla YA tiene un segmento ahí
        // (su segunda mitad): es otro renglón de esa columna, no
        // la misma fila; no entra.
        assert!(
            !previa_en_region(&linea(403.6, 89.6, "oscurecida por densas nubes de polvo."), &ancla, &columnas, hueco),
            "una línea en una columna que el ancla ya ocupa no entra"
        );
        // (v0.47, WB-4c) El mismo pie de p119, a x 406,7, queda
        // fuera del tramo del ancla (que termina en ~380): es de
        // otro flujo; no entra aunque su x sea columna conocida.
        // Aquí el ancla llega a 453,6 (fragmento de 50 pt), así que
        // la previa de control va a 470, fuera de su tramo.
        assert!(
            !previa_en_region(&linea(470.0, 89.6, "pie fuera del tramo"), &ancla, &columnas, hueco),
            "una línea fuera del tramo del ancla no entra"
        );
    }

    #[test]
    fn titulo_partido_sobre_la_banda_no_lleva_sombreado() {
        // (v0.42, punto 8) El título del cap. 47 se parte en el PDF:
        // línea 1 «47. El germen» sobre la banda (y=201.9) y línea 2
        // «de las galaxias» debajo (y=230.7, sobre blanco). El
        // solape del párrafo con la banda pintada es ~0.43 < 0.5: el
        // párrafo NO lleva sombreado (un bloque azul detrás de la
        // línea 2 sería inventado). Que se parta no es un defecto.
        use crate::pdf_entrada::Relleno;
        let mut f1 = fragmento_en(231.3, 201.9, "47. El germen");
        f1.tamano = 28.3;
        f1.ancho = 175.6;
        f1.color = Some((152, 167, 218));
        let mut f2 = fragmento_en(275.1, 230.7, "de las galaxias");
        f2.tamano = 28.3;
        f2.ancho = 173.7;
        f2.color = Some((152, 167, 218));
        let lineas = vec![
            Linea {
                fragmentos: vec![f1],
                x: 231.3,
                y: 201.9,
                tamano: 28.3,
                capitular: None,
            },
            Linea {
                fragmentos: vec![f2],
                x: 275.1,
                y: 230.7,
                tamano: 28.3,
                capitular: None,
            },
        ];
        let rellenos = vec![Relleno {
            x0: 0.0,
            y0: 180.0,
            x1: 612.0,
            y1: 201.7,
            color: (25, 72, 160),
            rect_original: Some((0.0, -5.2, 612.0, 201.7)),
        }];
        let b = parrafo_de_lineas(
            &lineas,
            None,
            306.0,
            &[],
            &rellenos,
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &Config::default(),
            10.0,
        );
        if let Bloque::Parrafo { sombreado, .. } = &b {
            assert!(
                sombreado.is_none(),
                "el título partido no lleva sombreado, sombreado={:?}",
                sombreado
            );
        } else {
            panic!("parrafo_de_lineas debe devolver un párrafo");
        }
    }

    #[test]
    fn rectangulo_sin_imagen_se_conserva() {
        // Un rectángulo con trazo que no enmarca ninguna foto es
        // contenido propio y se emite como forma.
        let dib = rectangulo(100.0, 100.0, 200.0, 150.0, true, None);
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &[], 612.0, 0.0, &[], f32::INFINITY, &mut doc, &mut reporte, &Config::default());
        assert!(b.is_some(), "un marco sin foto es contenido propio");
    }

    #[test]
    fn panel_corto_con_relleno_y_texto_es_fondo() {
        // (v0.60, R11) Panel corto del doc 2: rectángulo 482×46 pt,
        // relleno DDEBF7, sin trazo propio (el BOX son 4 trazos
        // sueltos), texto dentro. Antes pedía >60 pt de alto y salía
        // en línea con detras inerte; ahora es fondo anclado a su
        // párrafo portador y detrás del texto.
        let dib = rectangulo(56.7, 200.0, 481.9, 46.0, false, Some((0xDD, 0xEB, 0xF7)));
        let mut f = fragmento_en(70.0, 220.0, "Resumen del mes: las ventas crecieron 12%.");
        f.tamano = 11.0;
        f.ancho = 400.0;
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &[], 595.28, 0.0, &[f], f32::INFINITY, &mut doc, &mut reporte, &Config::default());
        match b {
            Some(Bloque::Forma {
                anclado,
                detras,
                ancla_parrafo,
                ..
            }) => {
                assert!(
                    anclado && detras && ancla_parrafo,
                    "el panel corto es fondo anclado detrás"
                );
            }
            otro => panic!("el panel corto debe emitirse como forma, hay {:?}", otro),
        }
    }

    #[test]
    fn panel_corto_estrecho_no_es_fondo() {
        // (v0.60, R11) Negativo: mismo panel corto pero estrecho
        // (200 pt < 0,6×595,28): no es fondo de su texto, queda en
        // línea como antes.
        let dib = rectangulo(56.7, 200.0, 200.0, 46.0, false, Some((0xDD, 0xEB, 0xF7)));
        let mut f = fragmento_en(70.0, 220.0, "Resumen del mes: las ventas crecieron 12%.");
        f.tamano = 11.0;
        f.ancho = 150.0;
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &[], 595.28, 0.0, &[f], f32::INFINITY, &mut doc, &mut reporte, &Config::default());
        match b {
            Some(Bloque::Forma {
                anclado,
                ancla_parrafo,
                ..
            }) => {
                assert!(
                    !anclado && !ancla_parrafo,
                    "el panel corto estrecho no se ancla como fondo"
                );
            }
            otro => panic!("el panel corto debe emitirse como forma, hay {:?}", otro),
        }
    }

    #[test]
    fn panel_corto_blanco_o_vacio_no_es_fondo() {
        // (v0.60, R11) Negativos: relleno blanco, o sin contenido
        // dentro, no abren la vía del panel corto. El panel blanco
        // va con pagina_con_fondo=true: sobre página blanca y sin
        // trazo la regla v0.21 lo descarta por invisible, y aquí lo
        // que se comprueba es el gate de R11, no ese descarte.
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let dib_blanco = rectangulo(56.7, 200.0, 481.9, 46.0, false, Some((255, 255, 255)));
        let mut f = fragmento_en(70.0, 220.0, "Texto dentro del panel blanco.");
        f.tamano = 11.0;
        f.ancho = 200.0;
        let b = bloque_dibujo(&dib_blanco, false, true, &[], 595.28, 0.0, &[f], f32::INFINITY, &mut doc, &mut reporte, &Config::default());
        match b {
            Some(Bloque::Forma { anclado, .. }) => {
                assert!(!anclado, "el panel corto blanco no se ancla como fondo");
            }
            otro => panic!("el panel blanco debe emitirse como forma, hay {:?}", otro),
        }
        let dib_vacio = rectangulo(56.7, 200.0, 481.9, 46.0, false, Some((0xDD, 0xEB, 0xF7)));
        let b = bloque_dibujo(&dib_vacio, false, false, &[], 595.28, 0.0, &[], f32::INFINITY, &mut doc, &mut reporte, &Config::default());
        match b {
            Some(Bloque::Forma { anclado, .. }) => {
                assert!(!anclado, "el panel corto vacío no se ancla como fondo");
            }
            otro => panic!("el panel vacío debe emitirse como forma, hay {:?}", otro),
        }
    }

    #[test]
    fn banda_negra_con_texto_blanco_va_detras_en_diapositiva() {
        // (v0.43, punto 6d) La banda negra del código de barras de
        // la contraportada del Cosmos (31×3 pt, texto blanco
        // «ISBN: …» dentro) es una tarjeta de color con texto: la
        // forma va anclada DETRÁS del texto (detras), no delante,
        // para que no tape el texto que se lee sobre ella. Vale
        // para cualquier color de relleno, no solo blanco.
        let dib = rectangulo(228.6, 243.0, 31.0, 3.0, false, Some((0, 0, 0)));
        let mut f = fragmento_en(230.0, 246.0, "ISBN: 978-84-00-08535-3");
        f.tamano = 6.0;
        f.ancho = 28.0;
        f.color = Some((255, 255, 255));
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, true, true, &[], 294.0, 0.0, &[f], f32::INFINITY, &mut doc, &mut reporte, &Config::default());
        match b {
            Some(Bloque::Forma { anclado, detras, .. }) => {
                assert!(anclado && detras, "la banda con texto va anclada detrás");
            }
            otro => panic!("la banda debe emitirse como forma, hay {:?}", otro),
        }
    }

    fn fragmento_en(x: f32, y: f32, texto: &str) -> crate::pdf_entrada::Fragmento {
        crate::pdf_entrada::Fragmento {
            texto: texto.to_string(),
            x,
            y,
            tamano: 10.0,
            negrita: false,
            cursiva: false,
            ancho: 50.0,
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
    fn marco_de_grupo_de_dos_fotos_se_descarta() {
        // R1 (v0.39, ítem 5): Cosmos p23, marco azul 508×442 con 2
        // fotos dentro (área 5.4× la de las fotos). El filete se
        // pierde; las fotos quedan intactas.
        let dib = rectangulo(50.0, 50.0, 508.0, 442.0, true, None);
        let imgs = [
            imagen(60.0, 60.0, 159.0, 118.0),
            imagen(400.0, 60.0, 158.0, 152.0),
        ];
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &imgs, 612.0, 0.0, &[], 500.0, &mut doc, &mut reporte, &Config::default());
        assert!(b.is_none(), "el marco de un grupo de fotos es un filete");
    }

    #[test]
    fn marco_de_grupo_con_rotulo_sobre_la_foto_se_descarta() {
        // R1 (v0.39): el rótulo impreso SOBRE la foto («12 34» en la
        // Figura 4.1, p25) no es contenido del marco: el marco se
        // descarta aunque haya texto dentro de él, si ese texto cae
        // sobre una foto contenida.
        let dib = rectangulo(220.6, 73.7, 339.0, 111.2, true, None);
        let imgs = [imagen(220.6, 73.7, 339.0, 111.2)];
        let frags = [fragmento_en(229.4, 171.5, "12 34")];
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &imgs, 612.0, 0.0, &frags, 500.0, &mut doc, &mut reporte, &Config::default());
        assert!(b.is_none(), "el rótulo sobre la foto no salva el marco");
    }

    #[test]
    fn marco_de_grupo_con_texto_dentro_se_conserva() {
        // R1 no dispara si hay texto dentro del marco: puede ser un
        // cuadro con contenido.
        let dib = rectangulo(50.0, 50.0, 508.0, 442.0, true, None);
        let imgs = [imagen(60.0, 60.0, 159.0, 118.0)];
        let frags = [fragmento_en(100.0, 300.0, "Texto dentro")];
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &imgs, 612.0, 0.0, &frags, 500.0, &mut doc, &mut reporte, &Config::default());
        assert!(b.is_some(), "un marco con texto dentro es contenido");
    }

    #[test]
    fn regla_del_folio_bajo_el_cuerpo_se_descarta() {
        // R2 (v0.39, ítem 5): regla gris 44×7 pt bajo el cuerpo
        // (cuerpo hasta 540, regla en y=564). El folio numérico ya
        // vive en el pie como campo PAGE.
        let dib = rectangulo(569.0, 564.0, 44.0, 7.0, false, Some((0xD5, 0xD6, 0xD8)));
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &[], 612.0, 0.0, &[], 540.0, &mut doc, &mut reporte, &Config::default());
        assert!(b.is_none(), "la regla del folio es mobiliario del pie");
    }

    #[test]
    fn sello_pequeno_a_la_altura_del_titulo_se_ancla() {
        // (v0.43, punto D) Boleta de primaria: el círculo guinda del
        // logotipo (28 pt, sin texto dentro) arranca a la altura de
        // la primera línea de texto (su borde superior está 0.8 pt
        // por encima de ella, no 8 pt): va anclado en su posición
        // medida, no en línea al inicio del flujo.
        let mut dib = rectangulo(499.0, 94.5, 27.7, 27.3, false, Some((0x54, 0x0C, 0x2C)));
        dib.forma = Some(FormaNativa::Elipse);
        let frags = [fragmento_en(233.0, 105.3, "SISTEMA EDUCATIVO NACIONAL")];
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &[], 612.0, 0.0, &frags, 500.0, &mut doc, &mut reporte, &Config::default());
        match b {
            Some(Bloque::Forma { anclado, .. }) => {
                assert!(anclado, "el sello del membrete va anclado, no en línea");
            }
            otro => panic!("se esperaba una Forma, hay {:?}", otro),
        }
    }

    #[test]
    fn forma_pequena_dentro_del_cuerpo_sigue_en_linea() {
        // La misma forma pequeña, en mitad del cuerpo y sin tocar sus
        // bordes, sigue en línea: no es mobiliario de página.
        let dib = rectangulo(100.0, 300.0, 30.0, 20.0, false, Some((0x54, 0x0C, 0x2C)));
        let frags = [
            fragmento_en(233.0, 105.3, "SISTEMA EDUCATIVO NACIONAL"),
            fragmento_en(50.0, 500.0, "Texto del cuerpo"),
        ];
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &[], 612.0, 0.0, &frags, 500.0, &mut doc, &mut reporte, &Config::default());
        match b {
            Some(Bloque::Forma { anclado, .. }) => {
                assert!(!anclado, "dentro del cuerpo la forma sigue en línea");
            }
            otro => panic!("se esperaba una Forma, hay {:?}", otro),
        }
    }

    #[test]
    fn marco_recortado_por_cropbox_se_descarta_con_su_rect_pintado() {
        // (v0.41, punto 2; v0.42, punto 4) Fig 1.2 del Cosmos (PDF
        // p16): el marco 339×332.9 pt de la foto se pintó en y
        // 73.7..406.6 y el CropBox lo recorta a y 180..406.6
        // (339×226.6). La foto ya NO conserva su caja original: el
        // punto 4 recorta su ráster a lo visible (51.8, 180,
        // 339.4×226.6) y guarda la pintada en rect_original
        // (51.8, 72.4, 391.2, 406.6). Con los dos rectángulos
        // pintados, el marco se descarta como en v0.39.
        let mut dib = rectangulo(52.4, 180.0, 339.0, 226.6, true, None);
        dib.rect_original = Some((52.4, 73.7, 391.4, 406.6));
        let mut img = imagen(51.8, 180.0, 339.4, 226.6);
        img.rect_original = Some((51.8, 72.4, 391.2, 406.6));
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &[img], 612.0, 180.0, &[], f32::INFINITY, &mut doc, &mut reporte, &Config::default());
        assert!(b.is_none(), "el marco recortado de su foto se descarta");
    }

    #[test]
    fn respaldo_de_imagen_recortada_se_descarta_con_su_rect_pintado() {
        // (v0.42, punto 4) Regresión del recorte del ráster
        // (132→146 marcos vacíos en el Cosmos): un rectángulo
        // blanco respaldo de una foto que cruza el CropBox. La foto
        // pintada es 100×300 en (50, 0) y queda visible solo su
        // tercio inferior (50, 200, 100×100); su respaldo, igual de
        // grande, se recorta igual. Sin el rectángulo pintado de la
        // imagen, el respaldo no coincide con lo visible (300 pt de
        // alto frente a 100) y resucita como marco vacío; con él, se
        // descarta. La página tiene fondo, así que el descarte no
        // puede venir de la rama blanca sin fondo: lo decide la
        // coincidencia con la foto.
        let mut dib = rectangulo(50.0, 200.0, 100.0, 100.0, false, Some((255, 255, 255)));
        dib.rect_original = Some((50.0, 0.0, 150.0, 300.0));
        let mut img = imagen(50.0, 200.0, 100.0, 100.0);
        img.rect_original = Some((50.0, 0.0, 150.0, 300.0));
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, true, &[img], 612.0, 200.0, &[], f32::INFINITY, &mut doc, &mut reporte, &Config::default());
        assert!(b.is_none(), "el respaldo de una foto recortada se descarta");
    }

    #[test]
    fn respaldo_de_imagen_recortada_sin_rect_pintado_se_conserva() {
        // Control del test anterior: sin rect_original en la imagen
        // no hay con qué decidir el consumo y el respaldo recortado
        // se conserva (era el comportamiento del punto 4 sin este
        // arreglo). El rect_original lo pone aplicar_cropbox; una
        // imagen sin él no viene de un recorte.
        let mut dib = rectangulo(50.0, 200.0, 100.0, 100.0, false, Some((255, 255, 255)));
        dib.rect_original = Some((50.0, 0.0, 150.0, 300.0));
        let img = imagen(50.0, 200.0, 100.0, 100.0);
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, true, &[img], 612.0, 200.0, &[], f32::INFINITY, &mut doc, &mut reporte, &Config::default());
        assert!(b.is_some(), "sin rectángulo pintado de la imagen no se puede decidir el consumo");
    }

    #[test]
    fn rectangulo_pequeno_dentro_del_cuerpo_se_conserva() {
        // R2 no dispara dentro del cuerpo (y <= y_cuerpo_max): un
        // chip de color o una viñeta cuadrada es contenido.
        let dib = rectangulo(100.0, 200.0, 44.0, 7.0, false, Some((0xD5, 0xD6, 0xD8)));
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &[], 612.0, 0.0, &[], 540.0, &mut doc, &mut reporte, &Config::default());
        assert!(b.is_some(), "un recto pequeño del cuerpo es contenido");
    }

    #[test]
    fn banda_recortada_por_el_cropbox_sigue_siendo_banda() {
        // (v0.40) Banda de capítulo del Cosmos recortada: de
        // (0,-5.2,612.1,206.8) queda la franja visible (0,180,612.1,
        // 21.6), que el visor sí muestra (azul en lo alto de la
        // página). Con borde visible 180 sigue siendo banda
        // (anclada detrás del texto); sin CropBox (borde 0) una
        // franja de 21.6 pt no llega a 40 pt y no es banda.
        let dib = rectangulo(0.0, 180.0, 612.1, 21.6, false, Some((25, 72, 160)));
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &[], 612.0, 180.0, &[], f32::INFINITY, &mut doc, &mut reporte, &Config::default());
        match b {
            Some(Bloque::Forma { anclado, detras, .. }) => {
                assert!(anclado && detras, "la franja visible es banda anclada");
            }
            otro => panic!("se esperaba Forma de banda, hay {:?}", otro),
        }
        let mut doc = DocumentoSalida::default();
        let mut reporte = ReporteReconstruccion::default();
        let b = bloque_dibujo(&dib, false, false, &[], 612.0, 0.0, &[], f32::INFINITY, &mut doc, &mut reporte, &Config::default());
        match b {
            Some(Bloque::Forma { anclado, detras, .. }) => {
                assert!(!(anclado && detras), "sin CropBox la franja no es banda");
            }
            otro => panic!("se esperaba Forma en línea, hay {:?}", otro),
        }
    }

    fn parrafo_antes_imagen(despues: f32) -> Bloque {
        Bloque::Parrafo {
            corridas: vec![],
            estilo: Estilo::Normal,
            lista: None,
            espacio_antes_pt: 0.0,
            espacio_despues_pt: despues,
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
            fin: (565.5, 11.0),
            paso_linea_pt: 15.5,
            borde_inferior: None,
            linea_exacta_panel: false,
        }
    }

    #[test]
    fn hueco_ya_pagado_descuenta_la_imagen_en_linea() {
        // (v0.80, R105) Racha anclada con espaciador de 160 pt
        // (intervalo [100,260]) y la misma figura como imagen en
        // línea de 120 pt en ese intervalo: el espaciador queda
        // en el resto (40), no paga la figura dos veces. Sin
        // imagen en el intervalo, el espaciador no se toca.
        let forma = Bloque::Forma {
            forma: FormaNativa::Rectangulo,
            x_pt: 50.0,
            y_pt: 100.0,
            ancho_pt: 400.0,
            alto_pt: 150.0,
            grosor_pt: 0.0,
            color_trazo: (0, 0, 0),
            color_relleno: None,
            con_trazo: false,
            anclado: true,
            detras: false,
            ancla_parrafo: true,
            rect_original: None,
            polilineas: vec![],
            espacio_antes_pt: 0.0,
            texto_dentro: Vec::new(),
            de_racimo: false,
            punteado: None,
        };
        let mut bloques = vec![
            (imagen_alto(120.0), 110.0),
            (forma.clone(), 100.0),
            (Bloque::Espaciador { alto_pt: 160.0 }, 260.0),
        ];
        assert_eq!(descontar_hueco_ya_pagado(&mut bloques), 1);
        match &bloques[2].0 {
            Bloque::Espaciador { alto_pt } => {
                assert!((*alto_pt - 40.0).abs() < 0.01, "resto: {alto_pt}")
            }
            otro => panic!("se esperaba Espaciador, hay {:?}", otro),
        }
        let mut sin_pago = vec![
            (forma, 100.0),
            (Bloque::Espaciador { alto_pt: 160.0 }, 260.0),
        ];
        assert_eq!(descontar_hueco_ya_pagado(&mut sin_pago), 0);
        match &sin_pago[1].0 {
            Bloque::Espaciador { alto_pt } => assert!((*alto_pt - 160.0).abs() < 0.01),
            otro => panic!("se esperaba Espaciador, hay {:?}", otro),
        }
    }

    #[test]
    fn doble_paga_columnas_se_topa_al_hueco() {
        // (v0.81, R111) En columnas, espaciador 84,5 + antes 72
        // sobre un hueco real de ~16 pt: la suma se topa al hueco.
        // Fuera de columnas no se toca.
        let mut prev = parrafo_antes_imagen(10.0);
        if let Bloque::Parrafo { fin, .. } = &mut prev {
            *fin = (543.0, 0.0);
        }
        let mut sig = parrafo_antes_imagen(0.0);
        if let Bloque::Parrafo { corridas, espacio_antes_pt, .. } = &mut sig {
            *espacio_antes_pt = 72.0;
            corridas.push(Corrida {
                texto: "Este".to_string(),
                negrita: false,
                cursiva: false,
                subrayado: false,
                tachado: false,
                vert_align: crate::lineas::VertAlign::Ninguno,
                resaltado: None,
                tamano: 10.5,
                fuente: "Arial".to_string(),
                color: None,
                enlace: None,
                enlace_interno: None,
                nota_pie: None,
                campo_formulario: None,
                lang: None,
                espaciado_letra_pt: 0.0,
            });
        }
        let cols = Bloque::CambioColumnas {
            num: 2,
            espacio_pt: 18.0,
            ancho_pt: 595.0,
            alto_pt: 842.0,
            minimo: false,
        };
        let mut bloques = vec![
            (cols, 356.0),
            (prev.clone(), 461.0),
            (Bloque::Espaciador { alto_pt: 84.5 }, 565.0),
            (sig.clone(), 566.0),
        ];
        assert_eq!(topar_doble_paga_columnas(&mut bloques), 1);
        let total = match (&bloques[2].0, &bloques[3].0) {
            (
                Bloque::Espaciador { alto_pt },
                Bloque::Parrafo { espacio_antes_pt, .. },
            ) => alto_pt + espacio_antes_pt + 10.0,
            _ => panic!("bloques inesperados"),
        };
        assert!(total <= 17.0, "suma topada al hueco: {total}");
        let mut sin_cols = vec![
            (prev, 461.0),
            (Bloque::Espaciador { alto_pt: 84.5 }, 565.0),
            (sig, 566.0),
        ];
        assert_eq!(topar_doble_paga_columnas(&mut sin_cols), 0);
    }

    fn imagen_en_linea() -> Bloque {
        imagen_alto(133.4)
    }

    fn imagen_alto(alto: f32) -> Bloque {
        Bloque::Imagen {
            medio: 0,
            ancho_pt: 100.0,
            alto_pt: alto,
            descripcion: None,
            alineacion: crate::modelo::Alineacion::Centro,
            espacio_antes_pt: 0.0,
            sombreado: None,
            sangria_izquierda_pt: None,
            sangria_derecha_pt: None,
            keep_next: false,
        }
    }

    fn dibujo_en_linea(alto: f32) -> Bloque {
        Bloque::Dibujo {
            medio: 0,
            x_pt: 0.0,
            y_pt: 0.0,
            ancho_pt: 100.0,
            alto_pt: alto,
            anclado: false,
            ancla_parrafo: false,
            espacio_antes_pt: 0.0,
        }
    }

    #[test]
    fn antes_imagen_descuenta_el_despues_del_parrafo() {
        // Hueco real párrafo→imagen: 575.9 − (565.5 + 0.212×11) = 8.1.
        // El párrafo ya lleva después 5.0 hacia esta imagen: el antes
        // es el resto (3.0), no el hueco entero (8.0).
        let mut bloques = vec![
            (parrafo_antes_imagen(5.0), 100.0),
            (imagen_en_linea(), 575.9),
        ];
        espaciado_alrededor_imagenes(&mut bloques, false);
        match &bloques[1].0 {
            Bloque::Imagen {
                espacio_antes_pt, ..
            } => assert!(
                (*espacio_antes_pt - 3.0).abs() < 0.01,
                "antes = hueco − después: {espacio_antes_pt}"
            ),
            otro => panic!("se esperaba Imagen, hay {:?}", otro),
        }
    }

    #[test]
    fn antes_imagen_sin_despues_es_el_hueco_entero() {
        let mut bloques = vec![
            (parrafo_antes_imagen(0.0), 100.0),
            (imagen_en_linea(), 575.9),
        ];
        espaciado_alrededor_imagenes(&mut bloques, false);
        match &bloques[1].0 {
            Bloque::Imagen {
                espacio_antes_pt, ..
            } => assert!(
                (*espacio_antes_pt - 8.0).abs() < 0.01,
                "antes = hueco entero: {espacio_antes_pt}"
            ),
            otro => panic!("se esperaba Imagen, hay {:?}", otro),
        }
    }

    #[test]
    fn antes_imagen_en_panel_no_descuenta() {
        // En panel impuesto el después lo reescribe la recurrencia
        // después de este pase: no se descuenta aquí.
        let mut bloques = vec![
            (parrafo_antes_imagen(5.0), 100.0),
            (imagen_en_linea(), 575.9),
        ];
        espaciado_alrededor_imagenes(&mut bloques, true);
        match &bloques[1].0 {
            Bloque::Imagen {
                espacio_antes_pt, ..
            } => assert!(
                (*espacio_antes_pt - 8.0).abs() < 0.01,
                "en panel el antes es el hueco entero: {espacio_antes_pt}"
            ),
            otro => panic!("se esperaba Imagen, hay {:?}", otro),
        }
    }

    #[test]
    fn antes_imagen_tras_imagen_mide_el_hueco() {
        // Dos imágenes en línea seguidas: la segunda llevaba antes
        // 0 (pegada) aunque en el PDF llevaran 20 pt entre medias.
        let mut bloques = vec![
            (imagen_alto(50.0), 100.0),
            (imagen_alto(30.0), 170.0),
        ];
        espaciado_alrededor_imagenes(&mut bloques, false);
        match &bloques[1].0 {
            Bloque::Imagen {
                espacio_antes_pt, ..
            } => assert!(
                (*espacio_antes_pt - 6.0).abs() < 0.01,
                "antes = hueco − exceso, acotado a 6 (R118): {espacio_antes_pt}"
            ),
            otro => panic!("se esperaba Imagen, hay {:?}", otro),
        }
    }

    #[test]
    fn r147_hueco_grande_entre_piezas_altas_se_paga_entero() {
        // Dos piezas altas (40 pt) con 40 pt de hueco: el tope
        // de 6 pt de R118 las desplazaba hacia arriba y el
        // hueco se compensaba después. Se paga hueco − exceso.
        let mut bloques = vec![
            (imagen_alto(40.0), 100.0),
            (imagen_alto(40.0), 180.0),
        ];
        espaciado_alrededor_imagenes(&mut bloques, false);
        match &bloques[1].0 {
            Bloque::Imagen {
                espacio_antes_pt, ..
            } => assert!(
                (*espacio_antes_pt - 39.0).abs() < 0.01,
                "antes = 40 − 1 de exceso: {espacio_antes_pt}"
            ),
            otro => panic!("se esperaba Imagen, hay {:?}", otro),
        }
    }

    #[test]
    fn antes_imagen_tras_imagen_pegada_queda_en_cero() {
        let mut bloques = vec![
            (imagen_alto(50.0), 100.0),
            (imagen_alto(30.0), 150.0),
        ];
        espaciado_alrededor_imagenes(&mut bloques, false);
        match &bloques[1].0 {
            Bloque::Imagen {
                espacio_antes_pt, ..
            } => assert!(
                (*espacio_antes_pt - 0.0).abs() < 0.01,
                "pegadas: antes 0: {espacio_antes_pt}"
            ),
            otro => panic!("se esperaba Imagen, hay {:?}", otro),
        }
    }

    #[test]
    fn hueco_tras_pieza_fina_descuenta_el_exceso_del_portador() {
        // (v0.84, R118) Línea fina de 3 pt con 18,5 pt de aire
        // hasta la pieza siguiente: se pagan 6 (acotado), no 0
        // como con la supresión R104 ni 18,5 enteros. Hueco
        // pequeño (8 pt) tras pieza alta: ya lo rinde la caja.
        let mut bloques = vec![
            (dibujo_en_linea(3.0), 100.0),
            (imagen_alto(70.0), 121.5),
        ];
        espaciado_alrededor_imagenes(&mut bloques, false);
        match &bloques[1].0 {
            Bloque::Imagen {
                espacio_antes_pt, ..
            } => assert!(
                (*espacio_antes_pt - 6.0).abs() < 0.01,
                "antes tras pieza fina: {espacio_antes_pt}"
            ),
            otro => panic!("se esperaba Imagen, hay {:?}", otro),
        }
        let mut bloques = vec![
            (imagen_alto(85.0), 100.0),
            (imagen_alto(85.0), 193.0),
        ];
        espaciado_alrededor_imagenes(&mut bloques, false);
        match &bloques[1].0 {
            Bloque::Imagen {
                espacio_antes_pt, ..
            } => assert!(
                *espacio_antes_pt == 0.0,
                "hueco pequeño ya rendido: {espacio_antes_pt}"
            ),
            otro => panic!("se esperaba Imagen, hay {:?}", otro),
        }
    }

    #[test]
    fn antes_dibujo_tras_dibujo_mide_el_hueco() {
        // Un dibujo rasterizado en línea es imagen en línea: el
        // hueco entre dos dibujos se mide igual que entre imágenes.
        let mut bloques = vec![
            (dibujo_en_linea(50.0), 100.0),
            (dibujo_en_linea(30.0), 170.0),
        ];
        espaciado_alrededor_imagenes(&mut bloques, false);
        match &bloques[1].0 {
            Bloque::Dibujo {
                espacio_antes_pt, ..
            } => assert!(
                (*espacio_antes_pt - 6.0).abs() < 0.01,
                "antes dibujo acotado a 6 (R118): {espacio_antes_pt}"
            ),
            otro => panic!("se esperaba Dibujo, hay {:?}", otro),
        }
    }

    #[test]
    fn antes_dibujo_tras_parrafo_descuenta_el_despues() {
        // Párrafo con después 5 seguido de dibujo con hueco 8.1:
        // el antes del dibujo es el resto (3.0), no el hueco entero.
        let mut bloques = vec![
            (parrafo_antes_imagen(5.0), 100.0),
            (dibujo_en_linea(133.4), 575.9),
        ];
        espaciado_alrededor_imagenes(&mut bloques, false);
        match &bloques[1].0 {
            Bloque::Dibujo {
                espacio_antes_pt, ..
            } => assert!(
                (*espacio_antes_pt - 3.0).abs() < 0.01,
                "antes dibujo = hueco − después: {espacio_antes_pt}"
            ),
            otro => panic!("se esperaba Dibujo, hay {:?}", otro),
        }
    }

    #[test]
    fn dibujo_anclado_no_recibe_antes() {
        // Un dibujo anclado flota: no consume flujo y su antes no
        // se mide (aunque vaya tras una imagen en línea).
        let mut anclado = dibujo_en_linea(30.0);
        if let Bloque::Dibujo { anclado: a, .. } = &mut anclado {
            *a = true;
        }
        let mut bloques = vec![(imagen_alto(50.0), 100.0), (anclado, 170.0)];
        espaciado_alrededor_imagenes(&mut bloques, false);
        match &bloques[1].0 {
            Bloque::Dibujo {
                espacio_antes_pt, ..
            } => assert!(
                (*espacio_antes_pt - 0.0).abs() < 0.01,
                "anclado: antes 0: {espacio_antes_pt}"
            ),
            otro => panic!("se esperaba Dibujo, hay {:?}", otro),
        }
    }

    fn parrafo_estilo(despues: f32, estilo: Estilo) -> Bloque {
        let mut b = parrafo_antes_imagen(despues);
        if let Bloque::Parrafo { estilo: e, .. } = &mut b {
            *e = estilo;
        }
        b
    }

    #[test]
    fn despues_descuenta_el_antes_del_encabezado_siguiente() {
        // (v0.77, R80) Párrafo con después 7 seguido de título
        // con antes EXPLÍCITO 10: el después queda en 0. El antes
        // de estilo ya no se descuenta: el escritor emite before
        // explícito en títulos y no se hereda.
        let mut titulo = parrafo_estilo(0.0, Estilo::Titulo2);
        if let Bloque::Parrafo { espacio_antes_pt, .. } = &mut titulo {
            *espacio_antes_pt = 10.0;
        }
        let mut bloques = vec![
            (parrafo_estilo(7.0, Estilo::Normal), 100.0),
            (titulo, 200.0),
        ];
        descontar_antes_siguiente(&mut bloques, false);
        match &bloques[0].0 {
            Bloque::Parrafo {
                espacio_despues_pt, ..
            } => assert!(
                (*espacio_despues_pt - 0.0).abs() < 0.01,
                "después descontado: {espacio_despues_pt}"
            ),
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
    }

    #[test]
    fn despues_descuenta_solo_lo_que_sobra() {
        let mut titulo = parrafo_estilo(0.0, Estilo::Titulo2);
        if let Bloque::Parrafo { espacio_antes_pt, .. } = &mut titulo {
            *espacio_antes_pt = 10.0;
        }
        let mut bloques = vec![
            (parrafo_estilo(15.0, Estilo::Normal), 100.0),
            (titulo, 200.0),
        ];
        descontar_antes_siguiente(&mut bloques, false);
        match &bloques[0].0 {
            Bloque::Parrafo {
                espacio_despues_pt, ..
            } => assert!(
                (*espacio_despues_pt - 5.0).abs() < 0.01,
                "después 15 − 10 = 5: {espacio_despues_pt}"
            ),
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
    }

    #[test]
    fn despues_no_medido_y_panel_no_se_tocan() {
        // Después −1.0 (no medido): no se descuenta nada.
        let mut bloques = vec![
            (parrafo_estilo(-1.0, Estilo::Normal), 100.0),
            (parrafo_estilo(0.0, Estilo::Titulo2), 200.0),
        ];
        descontar_antes_siguiente(&mut bloques, false);
        match &bloques[0].0 {
            Bloque::Parrafo {
                espacio_despues_pt, ..
            } => assert!(
                (*espacio_despues_pt - -1.0).abs() < 0.01,
                "no medido intacto: {espacio_despues_pt}"
            ),
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
        // En panel no se descuenta (la recurrencia reescribe el
        // después después de este pase).
        let mut bloques = vec![
            (parrafo_estilo(15.0, Estilo::Normal), 100.0),
            (parrafo_estilo(0.0, Estilo::Titulo2), 200.0),
        ];
        descontar_antes_siguiente(&mut bloques, true);
        match &bloques[0].0 {
            Bloque::Parrafo {
                espacio_despues_pt, ..
            } => assert!(
                (*espacio_despues_pt - 15.0).abs() < 0.01,
                "en panel intacto: {espacio_despues_pt}"
            ),
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
    }
}

#[cfg(test)]
mod pruebas_tarjeta_degradado {
    use super::*;
    use crate::pdf_entrada::{Degradado, Relleno};

    fn pagina_vacia() -> PaginaExtraida {
        PaginaExtraida {
            numero: 1,
            ancho_pt: 612.0,
            alto_pt: 792.0,
            rotacion: 0,
            cropbox: None,
            cropbox_descartado: None,
            cropbox_descartado_por_figura: false,
            fragmentos: vec![],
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

    fn fragmento_en(x: f32, y: f32, tamano: f32, ancho: f32) -> Fragmento {
        Fragmento {
            texto: "Título".to_string(),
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

    /// La caja del título de la portada del Cosmos, en coordenadas
    /// de su panel (427–577 × 350–465 pt, color dominante C9CCCE):
    /// degradado con texto encima, no página completa, sin relleno
    /// sólido ni foto que lo contenga.
    fn tarjeta_portada() -> Degradado {
        Degradado {
            x0: 427.0,
            y0: 350.0,
            x1: 577.0,
            y1: 465.0,
            color: (201, 204, 206),
        }
    }

    #[test]
    fn tarjeta_con_texto_encima_es_tarjeta() {
        let d = tarjeta_portada();
        // Centro del título "Un viaje al Cosmos" (462–558, base 380).
        let centros = vec![(510.0, 373.0)];
        assert!(es_tarjeta_degradado(&d, &centros, &[], &[], 612.0, 792.0));
    }

    #[test]
    fn degradado_sin_texto_no_es_tarjeta() {
        let d = tarjeta_portada();
        assert!(!es_tarjeta_degradado(&d, &[], &[], &[], 612.0, 792.0));
        // Texto fuera de la caja tampoco cuenta.
        assert!(!es_tarjeta_degradado(
            &d,
            &[(100.0, 100.0)],
            &[],
            &[],
            612.0,
            792.0
        ));
    }

    #[test]
    fn degradado_de_pagina_completa_no_es_tarjeta() {
        let d = Degradado {
            x0: 0.0,
            y0: 0.0,
            x1: 612.0,
            y1: 792.0,
            color: (201, 204, 206),
        };
        assert!(!es_tarjeta_degradado(
            &d,
            &[(300.0, 400.0)],
            &[],
            &[],
            612.0,
            792.0
        ));
    }

    #[test]
    fn relleno_solido_que_cubre_la_tarjeta_la_anula() {
        // Un rectángulo sólido que cubre ≥80% del degradado ya sale
        // como forma (bloque_dibujo): no se duplica la caja.
        let d = tarjeta_portada();
        let rellenos = vec![Relleno {
            x0: 427.0,
            y0: 350.0,
            x1: 577.0,
            y1: 465.0,
            color: (201, 204, 206),
            rect_original: None,
        }];
        assert!(!es_tarjeta_degradado(
            &d,
            &[(510.0, 373.0)],
            &rellenos,
            &[],
            612.0,
            792.0
        ));
    }

    #[test]
    fn degradado_respaldo_de_foto_no_es_tarjeta() {
        // El degradado contiene una foto y no es mucho mayor que
        // ella: es su respaldo, no una tarjeta con texto.
        let d = Degradado {
            x0: 100.0,
            y0: 100.0,
            x1: 200.0,
            y1: 180.0,
            color: (201, 204, 206),
        };
        let imagenes = vec![(105.0, 105.0, 195.0, 175.0)];
        assert!(!es_tarjeta_degradado(
            &d,
            &[(150.0, 140.0)],
            &[],
            &imagenes,
            612.0,
            792.0
        ));
    }

    #[test]
    fn formas_tarjeta_salen_ancladas_detras_en_diapositiva() {
        let mut pagina = pagina_vacia();
        pagina.es_panel_impuesto = true;
        pagina.fragmentos = vec![fragmento_en(462.0, 380.0, 14.0, 96.0)];
        pagina.degradados = vec![tarjeta_portada()];
        let formas = formas_tarjeta(&pagina, true).0;
        assert_eq!(formas.len(), 1, "la tarjeta sale como forma");
        match &formas[0].0 {
            Bloque::Forma {
                forma,
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                color_relleno,
                anclado,
                detras,
                ..
            } => {
                assert_eq!(*forma, crate::pdf_entrada::FormaNativa::Rectangulo);
                assert!((*x_pt - 427.0).abs() < 0.01, "x medida");
                assert!((*y_pt - 350.0).abs() < 0.01, "y medida");
                assert!((*ancho_pt - 150.0).abs() < 0.01, "ancho medido");
                assert!((*alto_pt - 115.0).abs() < 0.01, "alto medido");
                assert_eq!(*color_relleno, Some((201, 204, 206)));
                assert!(*anclado && *detras, "anclada detrás del texto");
            }
            otro => panic!("se esperaba Forma, hay {:?}", otro),
        }
        assert!((formas[0].1 - 350.0).abs() < 0.01);
    }

    #[test]
    fn formas_tarjeta_no_salen_en_pagina_normal() {
        // En páginas normales la forma anclada se separaría de su
        // texto si el flujo se reordena: ahí el degradado sigue
        // como sombreado de párrafo.
        let mut pagina = pagina_vacia();
        pagina.fragmentos = vec![fragmento_en(462.0, 380.0, 14.0, 96.0)];
        pagina.degradados = vec![tarjeta_portada()];
        assert!(formas_tarjeta(&pagina, false).0.is_empty());
    }

    #[test]
    fn parrafo_sobre_tarjeta_no_lleva_sombreado_en_diapositiva() {
        // (v0.43, punto 6b) El título sobre la tarjeta de degradado
        // de la portada no lleva sombreado C9CCCE en diapositiva:
        // el degradado se filtró antes de llegar al párrafo (la
        // tarjeta sale como forma detrás). Control: en página
        // normal el mismo párrafo sí lleva el sombreado (ahí la
        // forma no se puede anclar y el degradado sigue como
        // sombreado).
        use crate::lineas::Linea;
        use crate::reconstruccion_listas::EstadoListas;
        let linea = Linea {
            fragmentos: vec![fragmento_en(462.0, 380.0, 14.0, 96.0)],
            x: 462.0,
            y: 380.0,
            tamano: 14.0,
            capitular: None,
        };
        let degradados = vec![tarjeta_portada()];
        let mut estado = EstadoListas::default();
        let (bloques, _) = reconstruir_pagina(
            std::slice::from_ref(&linea),
            612.0,
            792.0,
            &[],
            &[],
            &[],
            &degradados,
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut None,
            true,
            &Config::default(),
        &[],
            &[],
        );
        assert_eq!(bloques.len(), 1, "bloques={:?}", bloques);
        match &bloques[0].0 {
            Bloque::Parrafo { sombreado, .. } => {
                assert!(
                    sombreado.is_none(),
                    "en diapositiva no hay sombreado: {:?}",
                    sombreado
                );
            }
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
        let mut estado = EstadoListas::default();
        let (bloques, _) = reconstruir_pagina(
            std::slice::from_ref(&linea),
            612.0,
            792.0,
            &[],
            &[],
            &[],
            &degradados,
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut None,
            false,
            &Config::default(),
        &[],
            &[],
        );
        match &bloques[0].0 {
            Bloque::Parrafo { sombreado, .. } => {
                assert_eq!(
                    sombreado.as_deref(),
                    Some("C9CCCE"),
                    "en página normal el degradado sigue como sombreado"
                );
            }
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
    }

    /// La caja gris de la portada del Cosmos, en coordenadas de su
    /// panel frontal (140,7–291,8 × 72,0–189,2 pt, C9CCCE): un
    /// rectángulo sólido con el título encima, no página completa,
    /// sin foto que lo contenga. Números reales de la sonda de la
    /// portada (v0.46, WF).
    fn caja_gris_portada() -> Relleno {
        Relleno {
            x0: 140.7,
            y0: 72.0,
            x1: 291.8,
            y1: 189.2,
            color: (201, 204, 206),
            rect_original: None,
        }
    }

    #[test]
    fn tarjeta_relleno_con_texto_encima_es_tarjeta() {
        // Centro del título «Un viaje al Cosmos» (153,8–271,6,
        // base 99,5, tam 14,5) dentro de la caja gris.
        let r = caja_gris_portada();
        assert!(es_tarjeta_relleno(&r, &[(212.7, 92.25)], &[], 293.8, 288.2));
    }

    #[test]
    fn tarjeta_relleno_de_pagina_completa_no_es_tarjeta() {
        // La contraportada es gris entera (95% × 98% del panel):
        // es fondo de página, no tarjeta.
        let r = Relleno {
            x0: 2.0,
            y0: 3.6,
            x1: 282.0,
            y1: 284.9,
            color: (201, 204, 206),
            rect_original: None,
        };
        assert!(!es_tarjeta_relleno(&r, &[(142.0, 142.0)], &[], 293.8, 288.2));
    }

    #[test]
    fn tarjeta_relleno_respaldo_de_foto_no_es_tarjeta() {
        // El relleno contiene una foto y no es mucho mayor que
        // ella: es su respaldo, no una tarjeta con texto.
        let r = Relleno {
            x0: 100.0,
            y0: 100.0,
            x1: 200.0,
            y1: 180.0,
            color: (201, 204, 206),
            rect_original: None,
        };
        let imagenes = vec![(105.0, 105.0, 195.0, 175.0)];
        assert!(!es_tarjeta_relleno(
            &r,
            &[(150.0, 140.0)],
            &imagenes,
            612.0,
            792.0
        ));
    }

    #[test]
    fn formas_tarjeta_relleno_salen_ancladas_detras_en_diapositiva() {
        let mut pagina = pagina_vacia();
        pagina.ancho_pt = 293.8;
        pagina.alto_pt = 288.2;
        pagina.es_panel_impuesto = true;
        pagina.fragmentos = vec![fragmento_en(153.8, 99.5, 14.5, 117.8)];
        pagina.rellenos = vec![caja_gris_portada()];
        let formas = formas_tarjeta(&pagina, true).1;
        assert_eq!(formas.len(), 1, "la tarjeta sale como forma");
        match &formas[0].0 {
            Bloque::Forma {
                forma,
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                color_relleno,
                anclado,
                detras,
                ..
            } => {
                assert_eq!(*forma, crate::pdf_entrada::FormaNativa::Rectangulo);
                assert!((*x_pt - 140.7).abs() < 0.01, "x medida");
                assert!((*y_pt - 72.0).abs() < 0.01, "y medida");
                assert!((*ancho_pt - 151.1).abs() < 0.01, "ancho medido");
                assert!((*alto_pt - 117.2).abs() < 0.01, "alto medido");
                assert_eq!(*color_relleno, Some((201, 204, 206)));
                assert!(*anclado && *detras, "anclada detrás del texto");
            }
            otro => panic!("se esperaba Forma, hay {:?}", otro),
        }
        assert!((formas[0].1 - 72.0).abs() < 0.01);
        assert!(
            formas_tarjeta(&pagina, false).1.is_empty(),
            "en página normal la forma no se ancla"
        );
    }

    /// Página de panel con los dos primeros párrafos de la portada
    /// del Cosmos (COLECCIÓN centrada + título a x=153,8), con los
    /// márgenes del documento (53 pt: el centrado se mide contra
    /// ellos, como en la conversión real).
    fn pagina_panel_portada() -> (PaginaExtraida, Vec<Linea>) {
        use crate::lineas::Linea;
        let mut pagina = pagina_vacia();
        pagina.ancho_pt = 293.8;
        pagina.alto_pt = 288.2;
        pagina.es_panel_impuesto = true;
        let mut f_coleccion = fragmento_en(141.6, 72.1, 5.1, 69.7);
        f_coleccion.texto = "COLECCIÓN DIVULGACIÓN".to_string();
        f_coleccion.color = Some((201, 204, 206));
        let mut f_titulo = fragmento_en(153.8, 99.5, 14.5, 117.8);
        f_titulo.texto = "Un viaje al Cosmos".to_string();
        f_titulo.color = Some((43, 75, 171));
        pagina.fragmentos = vec![f_coleccion.clone(), f_titulo.clone()];
        let lineas = vec![
            Linea {
                fragmentos: vec![f_coleccion],
                x: 141.6,
                y: 72.1,
                tamano: 5.1,
                capitular: None,
            },
            Linea {
                fragmentos: vec![f_titulo],
                x: 153.8,
                y: 99.5,
                tamano: 14.5,
                capitular: None,
            },
        ];
        (pagina, lineas)
    }

    #[test]
    fn panel_sangria_medida_titulo_portada() {
        // (v0.47, WC) La portada: el título no centra (su centro
        // está a 65,8 pt del centro del área con los márgenes del
        // documento) y lleva la sangría medida 153,8 − 2 = 151,8 pt;
        // la COLECCIÓN centrada no se toca.
        use crate::reconstruccion_listas::EstadoListas;
        let (pagina, lineas) = pagina_panel_portada();
        let mut estado = EstadoListas::default();
        let (mut bloques, _) = reconstruir_pagina(
            &lineas,
            293.8,
            288.2,
            &[],
            &[],
            &[],
            &[],
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut None,
            true,
            &Config::default(),
        &[],
            &[],
        );
        assert_eq!(bloques.len(), 2, "bloques={:?}", bloques);
        let n_sangria = ajustar_pagina_panel(&mut bloques, &pagina, 1.25, 12.0);
        assert_eq!(n_sangria, 1, "solo el título lleva sangría");
        // (v0.49, W3) El pase inserta el espaciador calibrado antes
        // del primer párrafo de texto: 72,1 − 2 − 20,65 − 0 − 0,8·7,2
        // = 43,69 pt (L₁ = 1,2×6,0: el suelo de 6 pt del paso medido
        // también vale aquí). Las líneas exactas salen de la
        // recurrencia: COLECCIÓN 7,20 y título (27,4 − 0,2·7,2)/0,8
        // = 32,45, ambas con la marca de panel.
        assert_eq!(bloques.len(), 3, "bloques={:?}", bloques);
        match &bloques[0].0 {
            Bloque::Espaciador { alto_pt } => {
                assert!(
                    (*alto_pt - 43.69).abs() < 0.2,
                    "espaciador calibrado: {}",
                    alto_pt
                );
            }
            otro => panic!("se esperaba Espaciador, hay {:?}", otro),
        }
        match &bloques[1].0 {
            Bloque::Parrafo {
                paso_linea_pt,
                linea_exacta_panel,
                ..
            } => {
                assert!(
                    (*paso_linea_pt - 7.2).abs() < 0.05,
                    "L COLECCIÓN: {}",
                    paso_linea_pt
                );
                assert!(*linea_exacta_panel, "COLECCIÓN con línea exacta");
            }
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
        match &bloques[2].0 {
            Bloque::Parrafo {
                paso_linea_pt,
                linea_exacta_panel,
                ..
            } => {
                assert!(
                    (*paso_linea_pt - 32.45).abs() < 0.05,
                    "L título: {}",
                    paso_linea_pt
                );
                assert!(*linea_exacta_panel, "título con línea exacta");
            }
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
        // COLECCIÓN sigue centrada, sin sangría nueva.
        match &bloques[1].0 {
            Bloque::Parrafo {
                centrado,
                sangria_izquierda_pt,
                ..
            } => {
                assert!(*centrado, "COLECCIÓN sigue centrada");
                assert!(
                    sangria_izquierda_pt.is_some(),
                    "COLECCIÓN conserva su sangría de centrado"
                );
            }
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
        // El título lleva la sangría medida 151,8.
        match &bloques[2].0 {
            Bloque::Parrafo {
                centrado,
                sangria_izquierda_pt,
                ..
            } => {
                assert!(!*centrado, "el título no centra");
                assert!(
                    (sangria_izquierda_pt.unwrap_or(-1.0) - 151.8).abs() < 0.2,
                    "sangría medida del título: {:?}",
                    sangria_izquierda_pt
                );
            }
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
    }

    #[test]
    fn panel_sin_imposicion_no_se_toca() {
        // (v0.47, WC) La misma página sin imposición: ni sangría
        // ni espaciador (el flujo manda en páginas normales).
        use crate::reconstruccion_listas::EstadoListas;
        let (mut pagina, lineas) = pagina_panel_portada();
        pagina.es_panel_impuesto = false;
        let mut estado = EstadoListas::default();
        let (mut bloques, _) = reconstruir_pagina(
            &lineas,
            293.8,
            288.2,
            &[],
            &[],
            &[],
            &[],
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut None,
            true,
            &Config::default(),
        &[],
            &[],
        );
        let n_sangria = ajustar_pagina_panel(&mut bloques, &pagina, 1.25, 12.0);
        assert_eq!(n_sangria, 0);
        assert_eq!(bloques.len(), 2, "bloques={:?}", bloques);
    }

    #[test]
    fn panel_parrafo_en_margen_sin_sangria() {
        // (v0.47, WC) Un párrafo que empieza en el margen (x0=2)
        // no lleva sangría: su borde no está lejos del margen.
        use crate::lineas::Linea;
        use crate::reconstruccion_listas::EstadoListas;
        let mut pagina = pagina_vacia();
        pagina.ancho_pt = 293.8;
        pagina.alto_pt = 288.2;
        pagina.es_panel_impuesto = true;
        let f = fragmento_en(2.0, 50.0, 10.0, 100.0);
        pagina.fragmentos = vec![f.clone()];
        let lineas = vec![Linea {
            fragmentos: vec![f],
            x: 2.0,
            y: 50.0,
            tamano: 10.0,
            capitular: None,
        }];
        let mut estado = EstadoListas::default();
        let (mut bloques, _) = reconstruir_pagina(
            &lineas,
            293.8,
            288.2,
            &[],
            &[],
            &[],
            &[],
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut None,
            true,
            &Config::default(),
        &[],
            &[],
        );
        let n_sangria = ajustar_pagina_panel(&mut bloques, &pagina, 1.25, 12.0);
        assert_eq!(n_sangria, 0, "bloques={:?}", bloques);
    }

    fn corrida_panel(texto: &str, tamano: f32) -> Corrida {
        Corrida {
            texto: texto.to_string(),
            negrita: false,
            cursiva: false,
            subrayado: false,
            tachado: false,
            vert_align: crate::lineas::VertAlign::Ninguno,
            resaltado: None,
            tamano,
            fuente: "Frutiger".to_string(),
            color: None,
            enlace: None,
            enlace_interno: None,
            nota_pie: None,
            campo_formulario: None,
            lang: None,
            espaciado_letra_pt: 0.0,
        }
    }

    #[test]
    fn panel_autores_tamano_mezclado_se_parte_en_tres() {
        // (v0.49, W3) Los autores de la portada llegan en un solo
        // párrafo (ANTXÓN 5,5 + SILBIA 5,5 + COORDINADORES 3,5, con
        // el espacio de unión que añade parrafo_de_lineas): con las
        // líneas fusionadas la recurrencia no cuadra, así que el pase
        // parte el párrafo en uno por línea visual. La descripción
        // uniforme (test siguiente) no se parte.
        let mut pagina = pagina_vacia();
        pagina.ancho_pt = 293.8;
        pagina.alto_pt = 288.2;
        pagina.es_panel_impuesto = true;
        pagina.fragmentos = vec![
            fragmento_en(155.0, 127.5, 5.5, 47.0),
            fragmento_en(155.0, 134.2, 5.5, 68.8),
            fragmento_en(155.0, 139.4, 3.7, 30.6),
        ];
        let mut bloques = vec![(
            Bloque::Parrafo {
                corridas: vec![
                    corrida_panel("ANTXÓN ALBERDI ", 5.5),
                    corrida_panel("SILBIA LÓPEZ DE LACALLE ", 5.5),
                    corrida_panel("COORDINADORES", 3.5),
                ],
                estilo: Estilo::Normal,
                lista: None,
                espacio_antes_pt: 0.0,
                espacio_despues_pt: 30.0,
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
                fin: (139.4, 3.5),
                paso_linea_pt: 0.0,
                borde_inferior: None,
                linea_exacta_panel: false,
            },
            127.5,
        )];
        let n_sangria = ajustar_pagina_panel(&mut bloques, &pagina, 1.25, 12.0);
        assert_eq!(n_sangria, 3, "los tres autores llevan sangría");
        assert_eq!(bloques.len(), 4, "bloques={:?}", bloques);
        match &bloques[0].0 {
            Bloque::Espaciador { alto_pt } => {
                assert!(
                    (*alto_pt - 99.09).abs() < 0.2,
                    "espaciador calibrado: {}",
                    alto_pt
                );
            }
            otro => panic!("se esperaba Espaciador, hay {:?}", otro),
        }
        let esperados = [
            ("ANTXÓN ALBERDI", 127.5, 7.2),
            ("SILBIA LÓPEZ DE LACALLE", 134.2, 6.575),
            ("COORDINADORES", 139.4, 4.85625),
        ];
        for (n, (texto, y, linea)) in esperados.iter().enumerate() {
            match &bloques[n + 1].0 {
                Bloque::Parrafo {
                    corridas,
                    fin,
                    paso_linea_pt,
                    linea_exacta_panel,
                    sangria_izquierda_pt,
                    espacio_despues_pt,
                    ..
                } => {
                    assert_eq!(corridas.len(), 1, "un párrafo por línea");
                    assert_eq!(corridas[0].texto, *texto, "sin espacio de unión");
                    assert!(
                        (fin.0 - *y).abs() < 0.01,
                        "fin en su baseline: {:?}",
                        fin
                    );
                    assert!(
                        (*paso_linea_pt - *linea).abs() < 0.01,
                        "L {}: {}",
                        texto,
                        paso_linea_pt
                    );
                    assert!(*linea_exacta_panel, "línea exacta en {}", texto);
                    assert!(
                        (sangria_izquierda_pt.unwrap_or(-1.0) - 153.0).abs() < 0.2,
                        "sangría 153,0 en {}: {:?}",
                        texto,
                        sangria_izquierda_pt
                    );
                    assert_eq!(*espacio_despues_pt, 0.0, "sin después residual");
                }
                otro => panic!("se esperaba Parrafo, hay {:?}", otro),
            }
        }
    }

    #[test]
    fn panel_descripcion_uniforme_no_se_parte() {
        // (v0.49, W3) Un párrafo de líneas uniformes (4,1 pt) no se
        // parte: su L la fija su propio vano (94,4−83,3)/2 = 5,55.
        let mut pagina = pagina_vacia();
        pagina.ancho_pt = 293.8;
        pagina.alto_pt = 288.2;
        pagina.es_panel_impuesto = true;
        pagina.fragmentos = vec![
            fragmento_en(57.2, 83.3, 4.1, 100.0),
            fragmento_en(57.2, 88.8, 4.1, 100.0),
            fragmento_en(57.2, 94.4, 4.1, 100.0),
        ];
        let mut bloques = vec![(
            Bloque::Parrafo {
                corridas: vec![
                    corrida_panel("Línea uno ", 4.1),
                    corrida_panel("Línea dos ", 4.1),
                    corrida_panel("Línea tres", 4.1),
                ],
                estilo: Estilo::Normal,
                lista: None,
                espacio_antes_pt: 0.0,
                espacio_despues_pt: 12.0,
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
                fin: (94.4, 4.1),
                paso_linea_pt: 0.0,
                borde_inferior: None,
                linea_exacta_panel: false,
            },
            83.3,
        )];
        let n_sangria = ajustar_pagina_panel(&mut bloques, &pagina, 1.25, 12.0);
        assert_eq!(n_sangria, 1, "la descripción lleva sangría");
        assert_eq!(bloques.len(), 2, "bloques={:?}", bloques);
        match &bloques[1].0 {
            Bloque::Parrafo {
                corridas,
                paso_linea_pt,
                linea_exacta_panel,
                ..
            } => {
                assert_eq!(corridas.len(), 3, "no se partió");
                assert!(
                    (*paso_linea_pt - 5.55).abs() < 0.01,
                    "L por vano: {}",
                    paso_linea_pt
                );
                assert!(*linea_exacta_panel, "línea exacta");
            }
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
    }

    #[test]
    fn parrafo_sobre_tarjeta_relleno_no_lleva_sombreado_en_diapositiva() {
        // (v0.46, WF) El título sobre la caja gris de la portada no
        // lleva sombreado C9CCCE en diapositiva: el relleno se
        // filtró antes de llegar al párrafo (la tarjeta sale como
        // forma detrás). Control: en página normal el mismo párrafo
        // sí lleva el sombreado.
        use crate::lineas::Linea;
        use crate::reconstruccion_listas::EstadoListas;
        let linea = Linea {
            fragmentos: vec![fragmento_en(153.8, 99.5, 14.5, 117.8)],
            x: 153.8,
            y: 99.5,
            tamano: 14.5,
            capitular: None,
        };
        let rellenos = vec![caja_gris_portada()];
        let mut estado = EstadoListas::default();
        let (bloques, _) = reconstruir_pagina(
            std::slice::from_ref(&linea),
            293.8,
            288.2,
            &[],
            &[],
            &rellenos,
            &[],
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut None,
            true,
            &Config::default(),
        &[],
            &[],
        );
        assert_eq!(bloques.len(), 1, "bloques={:?}", bloques);
        match &bloques[0].0 {
            Bloque::Parrafo { sombreado, .. } => {
                assert!(
                    sombreado.is_none(),
                    "en diapositiva no hay sombreado: {:?}",
                    sombreado
                );
            }
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
        let mut estado = EstadoListas::default();
        let (bloques, _) = reconstruir_pagina(
            std::slice::from_ref(&linea),
            293.8,
            288.2,
            &[],
            &[],
            &rellenos,
            &[],
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut None,
            false,
            &Config::default(),
        &[],
            &[],
        );
        match &bloques[0].0 {
            Bloque::Parrafo { sombreado, .. } => {
                assert_eq!(
                    sombreado.as_deref(),
                    Some("C9CCCE"),
                    "en página normal el relleno sigue como sombreado"
                );
            }
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
    }

    #[test]
    fn texto_claro_sobre_tarjeta_relleno_conserva_su_color() {
        // (v0.46, WF) «en 52 semanas» es blanco sobre la caja gris
        // de la portada: el post-pase de texto claro no lo oscurece
        // (la tarjeta es su fondo en la salida).
        use crate::lineas::Linea;
        use crate::reconstruccion_listas::EstadoListas;
        let mut f = fragmento_en(153.8, 110.1, 10.6, 68.1);
        f.texto = "en 52 semanas".to_string();
        f.color = Some((255, 255, 255));
        let linea = Linea {
            fragmentos: vec![f],
            x: 153.8,
            y: 110.1,
            tamano: 10.6,
            capitular: None,
        };
        let rellenos = vec![caja_gris_portada()];
        let mut estado = EstadoListas::default();
        let (bloques, _) = reconstruir_pagina(
            std::slice::from_ref(&linea),
            293.8,
            288.2,
            &[],
            &[],
            &rellenos,
            &[],
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut None,
            true,
            &Config::default(),
        &[],
            &[],
        );
        assert_eq!(bloques.len(), 1, "bloques={:?}", bloques);
        match &bloques[0].0 {
            Bloque::Parrafo {
                corridas, sombreado, ..
            } => {
                assert!(sombreado.is_none(), "sin sombreado: la tarjeta es la forma");
                assert_eq!(
                    corridas[0].color,
                    Some((255, 255, 255)),
                    "el blanco se conserva sobre la tarjeta"
                );
            }
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
    }

    #[test]
    fn titulo_blanco_sobre_fondo_de_pagina_conserva_su_color() {
        // (v0.46, WF) El título blanco de la contraportada vive
        // sobre el gris C9CCCE que cubre toda la página: el
        // post-pase lo salta (el relleno es el fondo de la página)
        // y el blanco no se oscurece — SIN pintarle sombreado: el
        // sombreado pintaba la caja del párrafo por encima de la
        // franja azul que vive detrás del título y la tapaba (la
        // franja salía en v0.45 y desapareció con el sombreado).
        use crate::lineas::Linea;
        use crate::reconstruccion_listas::EstadoListas;
        let mut f = fragmento_en(60.6, 41.4, 14.5, 121.1);
        f.texto = "Un viaje al Cosmos".to_string();
        f.color = Some((255, 255, 255));
        let linea = Linea {
            fragmentos: vec![f],
            x: 60.6,
            y: 41.4,
            tamano: 14.5,
            capitular: None,
        };
        let rellenos = vec![Relleno {
            x0: 2.0,
            y0: 3.6,
            x1: 282.0,
            y1: 284.9,
            color: (201, 204, 206),
            rect_original: None,
        }];
        let mut estado = EstadoListas::default();
        let (bloques, _) = reconstruir_pagina(
            std::slice::from_ref(&linea),
            293.8,
            288.2,
            &[],
            &[],
            &rellenos,
            &[],
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut None,
            true,
            &Config::default(),
        &[],
            &[],
        );
        assert_eq!(bloques.len(), 1, "bloques={:?}", bloques);
        match &bloques[0].0 {
            Bloque::Parrafo {
                corridas, sombreado, ..
            } => {
                assert!(
                    sombreado.is_none(),
                    "sin sombreado: el fondo de página ya es gris, y el sombreado taparía la franja azul detrás del título"
                );
                assert_eq!(
                    corridas[0].color,
                    Some((255, 255, 255)),
                    "el blanco se conserva sobre el fondo de página"
                );
            }
            otro => panic!("se esperaba Parrafo, hay {:?}", otro),
        }
    }
}

#[cfg(test)]
mod pruebas_sangria_derecha {
    use crate::reconstruccion_parrafos::sangria_derecha;

    /// Márgenes del Cosmos (arriba, derecha, abajo, izquierda).
    fn margenes_libro() -> (f32, f32, f32, f32) {
        (53.0, 51.0, 53.0, 53.0)
    }

    #[test]
    fn firma_prologo_a_la_derecha() {
        // "ANTXÓN ALBERDI", pág. 13 del Cosmos: x0=487.7, x1=558.6.
        let s = sangria_derecha(487.7, 558.6, 176.0, 612.0, margenes_libro(), &[]);
        assert!(s.is_some(), "la firma debe alinearse a la derecha");
        assert!((s.unwrap() - 2.4).abs() < 0.6);
        // "SILBIA LÓPEZ DE LACALLE": x0=456.4, x1=558.6.
        let s2 = sangria_derecha(456.4, 558.6, 188.8, 612.0, margenes_libro(), &[]);
        assert!(s2.is_some());
    }

    #[test]
    fn linea_de_cuerpo_no_se_mueve() {
        // Primera línea justificada de la pág. 13: ancha (332 pt).
        let s = sangria_derecha(221.5, 553.4, 86.0, 612.0, margenes_libro(), &[]);
        assert_eq!(s, None);
        // Última línea de un párrafo: empieza en el borde izquierdo.
        let s2 = sangria_derecha(221.5, 356.2, 150.3, 612.0, margenes_libro(), &[]);
        assert_eq!(s2, None);
    }

    #[test]
    fn linea_corta_lejos_del_borde_no_se_mueve() {
        // Línea corta que termina lejos del borde derecho.
        let s = sangria_derecha(300.0, 420.0, 200.0, 612.0, margenes_libro(), &[]);
        assert_eq!(s, None);
    }
}

#[cfg(test)]
mod pruebas_borde_titulo {
    use super::*;
    use crate::pdf_entrada::Fragmento;

    /// Números reales de Planetas, pág. 1 (título "Mercurio"):
    /// baseline 103,1 pt, tamaño mayor 17 pt, texto de 80,1 a 480,4 pt
    /// y regla de 80,37 a 480,37 pt a y=117,25 (hueco 14,1 pt).
    fn regla_planetas() -> ReglaHorizontal {
        ReglaHorizontal {
            y: 117.25,
            x0: 80.37,
            x1: 480.37,
            color: None,
            grosor_pt: 0.0,
        }
    }

    fn es_borde(regla: &ReglaHorizontal, verticales: &[ReglaVertical]) -> bool {
        regla_es_borde_titulo(regla, 103.1, 17.0, 80.1, 480.4, verticales)
    }

    #[test]
    fn regla_larga_bajo_titulo_es_borde() {
        assert!(es_borde(&regla_planetas(), &[]));
    }

    #[test]
    fn regla_corta_no_es_borde() {
        let corta = ReglaHorizontal {
            y: 117.25,
            x0: 80.37,
            x1: 200.0,
         color: None, grosor_pt: 0.0 };
        assert!(!es_borde(&corta, &[]));
    }

    #[test]
    fn regla_cruzada_por_vertical_no_es_borde() {
        // Una vertical que cruza la regla: es un borde de tabla.
        let vertical = ReglaVertical {
            x: 200.0,
            y0: 100.0,
            y1: 130.0,
         color: None, grosor_pt: 0.0 };
        assert!(!es_borde(&regla_planetas(), &[vertical]));
    }

    #[test]
    fn regla_lejos_no_es_borde() {
        // Hueco 30 pt (> 1,5 × 17): ya no está "justo debajo".
        let lejos = ReglaHorizontal {
            y: 133.1,
            x0: 80.37,
            x1: 480.37,
         color: None, grosor_pt: 0.0 };
        assert!(!es_borde(&lejos, &[]));
    }

    #[test]
    fn regla_encima_del_titulo_no_es_borde() {
        let encima = ReglaHorizontal {
            y: 100.0,
            x0: 80.37,
            x1: 480.37,
         color: None, grosor_pt: 0.0 };
        assert!(!es_borde(&encima, &[]));
    }

    #[test]
    fn regla_desplazada_del_ancho_texto_no_es_borde() {
        // Empieza 120 pt dentro del texto: no cubre el ancho.
        let desplazada = ReglaHorizontal {
            y: 117.25,
            x0: 200.0,
            x1: 480.37,
         color: None, grosor_pt: 0.0 };
        assert!(!es_borde(&desplazada, &[]));
    }

    fn corrida(texto: &str) -> Corrida {
        Corrida {
            texto: texto.to_string(),
            negrita: false,
            cursiva: false,
            subrayado: false,
            tachado: false,
            vert_align: VertAlign::Ninguno,
            resaltado: None,
            tamano: 11.0,
            fuente: String::new(),
            color: None,
            enlace: None,
            enlace_interno: None,
            nota_pie: None,
            campo_formulario: None,
            lang: None,
            espaciado_letra_pt: 0.0,
        }
    }

    fn titulo(texto: &str, fin: (f32, f32)) -> Bloque {
        Bloque::Parrafo {
            corridas: vec![corrida(texto)],
            estilo: Estilo::Titulo1,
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
            fin,
            paso_linea_pt: 0.0,
            borde_inferior: None,
            linea_exacta_panel: false,
        }
    }

    fn cuerpo(texto: &str, fin: (f32, f32)) -> Bloque {
        let mut b = titulo(texto, fin);
        if let Bloque::Parrafo { estilo, .. } = &mut b {
            *estilo = Estilo::Normal;
        }
        b
    }

    fn linea_texto(y: f32) -> Linea {
        Linea {
            fragmentos: vec![Fragmento {
                texto: "x".to_string(),
                x: 80.1,
                y,
                tamano: 11.3,
                negrita: false,
                cursiva: false,
                ancho: 400.3,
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
            }],
            x: 80.1,
            y,
            tamano: 11.3,
            capitular: None,
        }
    }

    fn con_borde(b: &Bloque) -> bool {
        matches!(b, Bloque::Parrafo { borde_inferior: Some(_), .. })
    }

    #[test]
    fn marcar_bordes_marca_solo_el_titulo_con_regla() {
        // Título con regla debajo, cuerpo con regla debajo (no es
        // título: no se marca) y título sin regla (no se marca).
        let lineas = vec![
            linea_texto(103.1),
            linea_texto(289.2),
            linea_texto(374.0),
        ];
        let reglas = vec![
            regla_planetas(),
            ReglaHorizontal {
                y: 303.35,
                x0: 80.37,
                x1: 480.37,
             color: None, grosor_pt: 0.0 },
        ];
        let mut bloques: Vec<(Bloque, f32)> = vec![
            (titulo("Mercurio", (103.1, 17.0)), 103.1),
            (cuerpo("Es el planeta", (289.2, 11.3)), 289.2),
            (titulo("Venus", (374.0, 17.0)), 374.0),
        ];
        let n = marcar_bordes_titulo(&mut bloques, &lineas, &reglas, &[], 792.0);
        assert_eq!(n, 1);
        assert!(con_borde(&bloques[0].0));
        assert!(!con_borde(&bloques[1].0));
        assert!(!con_borde(&bloques[2].0));
    }

    #[test]
    fn marcar_bordes_rechaza_regla_de_tabla() {
        // Título seguido de tabla: la regla entre el título y la
        // primera baseline de la tabla es el borde superior de la
        // tabla, no del título.
        let lineas = vec![linea_texto(100.0), linea_texto(110.0)];
        let reglas = vec![ReglaHorizontal {
            y: 114.0,
            x0: 80.37,
            x1: 480.37,
         color: None, grosor_pt: 0.0 }];
        let tabla = Bloque::Tabla {
            anchos_pt: vec![200.0, 200.0],
            encabezado: None,
            filas: vec![],
            con_bordes: true,
            bordes_medidos: None,
            titulo: None,
            medidas_fila: vec![],
            relleno_vertical_pt: 0.0,
            x_pt: None,
            sangria_pt: 0.0,
        };
        let mut bloques: Vec<(Bloque, f32)> = vec![
            (titulo("Datos", (100.0, 17.0)), 100.0),
            (tabla, 110.0),
        ];
        let n = marcar_bordes_titulo(&mut bloques, &lineas, &reglas, &[], 792.0);
        assert_eq!(n, 0);
        assert!(!con_borde(&bloques[0].0));
    }
}

#[cfg(test)]
mod pruebas_rotulos_figura {
    use super::*;
    use crate::pdf_entrada::Fragmento;
    use crate::reconstruccion_parrafos::rotulo_dentro_de_imagen;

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

    fn linea(texto: &str, x: f32, y: f32, tamano: f32, ancho: f32) -> Linea {
        Linea {
            fragmentos: vec![fragmento(texto, x, y, tamano, ancho)],
            x,
            y,
            tamano,
            capitular: None,
        }
    }

    #[test]
    fn rotulo_dentro_de_la_foto() {
        // (v0.37) La etiqueta "Rayos X (NASA/CXC/SAO)" de la Fig 1.2
        // cae dentro de la foto (x 51..391, y 72..406) y es un rótulo.
        let bordes = vec![(51.8, 390.8, 72.4, 406.4)];
        let l = linea("Rayos X (NASA/CXC/SAO)", 91.3, 228.6, 7.0, 90.0);
        assert_eq!(rotulo_dentro_de_imagen(&l, &bordes, &Config::default()), Some(0));
    }

    #[test]
    fn pie_no_es_rotulo() {
        // (v0.37) El pie "Figura 1.2..." aunque caiga dentro del
        // rectángulo de una imagen no es un rótulo interno.
        let bordes = vec![(51.8, 390.8, 72.4, 406.4)];
        let l = linea("Figura 1.2. La galaxia activa", 60.0, 400.0, 10.0, 200.0);
        assert_eq!(rotulo_dentro_de_imagen(&l, &bordes, &Config::default()), None);
    }

    #[test]
    fn texto_fuera_de_la_foto_no_es_rotulo() {
        // (v0.37) El cuerpo bajo la foto no es un rótulo.
        let bordes = vec![(51.8, 390.8, 72.4, 406.4)];
        let l = linea("La luz que no vemos", 60.0, 420.0, 10.5, 150.0);
        assert_eq!(rotulo_dentro_de_imagen(&l, &bordes, &Config::default()), None);
    }

    #[test]
    fn texto_grande_sobre_foto_no_es_rotulo() {
        // (v0.37) Un título grande sobre una foto no se toca.
        let bordes = vec![(0.0, 612.0, 0.0, 400.0)];
        let l = linea("EL UNIVERSO", 100.0, 200.0, 28.0, 300.0);
        assert_eq!(rotulo_dentro_de_imagen(&l, &bordes, &Config::default()), None);
    }

    #[test]
    fn rotulo_sale_como_cuadro_de_texto_sobre_la_foto() {
        // (v0.43, punto 7) La etiqueta "Rayos X (NASA/CXC/SAO)" de
        // la Fig 1.2 ya no sale como párrafo en flujo bajo la figura:
        // sale como cuadro de texto anclado sobre la foto, en su
        // posición medida, con su fondo en la foto (sobre_foto).
        use crate::reconstruccion_listas::EstadoListas;
        use crate::reconstruccion_parrafos::lineas_a_parrafos;
        let bordes = vec![(51.8, 390.8, 72.4, 406.4)];
        let lineas = vec![
            linea("Rayos X (NASA/CXC/SAO)", 91.3, 228.6, 7.0, 90.0),
            linea("La luz que no vemos", 60.0, 420.0, 10.5, 150.0),
        ];
        let mut estado = EstadoListas::default();
        let bloques = lineas_a_parrafos(
            &lineas,
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut None,
            None,
            306.0,
            1.2,
            0.0,
            &[],
            &[],
            &bordes,
            (53.0, 51.0, 53.0, 53.0),
            &Config::default(),
            0.0,
        );
        // Un párrafo de cuerpo + un cuadro de texto (el rótulo).
        assert_eq!(bloques.len(), 2, "bloques={:?}", bloques);
        let mut cuadros = 0;
        for (b, _) in &bloques {
            match b {
                Bloque::CuadroTexto {
                    x_pt,
                    y_pt,
                    ancho_pt,
                    sobre_foto,
                    parrafos,
                    ..
                } => {
                    cuadros += 1;
                    assert!(*sobre_foto, "el rótulo va sobre la foto");
                    assert!((*x_pt - 91.3).abs() < 0.01, "x medida: {}", x_pt);
                    assert!((*y_pt - 221.6).abs() < 0.01, "y medida: {}", y_pt);
                    assert!((*ancho_pt - 90.0).abs() < 0.01, "ancho medido");
                    let texto: String = parrafos
                        .iter()
                        .flat_map(|p| p.corridas.iter())
                        .map(|c| c.texto.clone())
                        .collect();
                    assert!(texto.contains("Rayos X"), "texto={}", texto);
                }
                Bloque::Parrafo { corridas, .. } => {
                    let texto: String =
                        corridas.iter().map(|c| c.texto.clone()).collect();
                    assert!(
                        !texto.contains("Rayos X"),
                        "el rótulo no queda en el flujo: {}",
                        texto
                    );
                }
                otro => panic!("bloque inesperado: {:?}", otro),
            }
        }
        assert_eq!(cuadros, 1, "exactamente un cuadro de texto");
    }

    #[test]
    fn rotulo_claro_sobre_foto_no_se_oscurece() {
        // (v0.43, punto 7) Un rótulo blanco sobre foto oscura sale
        // en el cuadro con su color: el post-pase no lo oscurece a
        // negro (sería invisible sobre la foto oscura).
        use crate::reconstruccion_listas::EstadoListas;
        use crate::reconstruccion_parrafos::{
            lineas_a_parrafos, oscurecer_texto_claro_sin_fondo,
        };
        let bordes = vec![(51.8, 390.8, 72.4, 406.4)];
        let mut l = linea("Crédito: NASA", 91.3, 228.6, 7.0, 60.0);
        l.fragmentos[0].color = Some((255, 255, 255));
        let lineas = vec![l];
        let mut estado = EstadoListas::default();
        let mut bloques = lineas_a_parrafos(
            &lineas,
            &mut estado,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut None,
            None,
            306.0,
            1.2,
            0.0,
            &[],
            &[],
            &bordes,
            (53.0, 51.0, 53.0, 53.0),
            &Config::default(),
            0.0,
        );
        assert_eq!(bloques.len(), 1);
        let n = oscurecer_texto_claro_sin_fondo(&mut bloques, &[]);
        assert_eq!(n, 0, "el rótulo claro sobre foto no se oscurece");
        if let Bloque::CuadroTexto { parrafos, .. } = &bloques[0].0 {
            assert_eq!(
                parrafos[0].corridas[0].color,
                Some((255, 255, 255)),
                "el blanco se conserva"
            );
        } else {
            panic!("se esperaba CuadroTexto, hay {:?}", bloques[0].0);
        }
    }
}

#[cfg(test)]
mod pruebas_w4_duplicado_y_palido {
    use super::*;
    use crate::reconstruccion_parrafos::es_color_claro;

    fn corrida_color(texto: &str, color: Option<(u8, u8, u8)>) -> Corrida {
        Corrida {
            texto: texto.to_string(),
            negrita: false,
            cursiva: false,
            subrayado: false,
            tachado: false,
            vert_align: VertAlign::Ninguno,
            resaltado: None,
            tamano: 9.0,
            fuente: String::new(),
            color,
            enlace: None,
            enlace_interno: None,
            nota_pie: None,
            campo_formulario: None,
            lang: None,
            espaciado_letra_pt: 0.0,
        }
    }

    fn cuadro(corridas: &[&str], relleno: Option<(u8, u8, u8)>) -> Bloque {
        Bloque::CuadroTexto {
            x_pt: 20.0,
            y_pt: 100.0,
            ancho_pt: 300.0,
            alto_pt: 30.0,
            parrafos: corridas
                .iter()
                .map(|t| ParrafoTexto {
                    corridas: vec![corrida_color(t, Some((47, 51, 60)))],
                    estilo: Estilo::Normal,
                    lista: None,
                    centrado: false,
                })
                .collect(),
            borde: None,
            relleno,
            sobre_foto: false,
            rotacion_grados: 0.0,
            ancla_parrafo: false,
            anclado: true,
            espacio_antes_pt: 0.0,
            radio_pt: 0.0,
        }
    }

    fn celda(texto: &str, sombreado: Option<&str>) -> Celda {
        use crate::documento_logico::Celda;
        let mut c = Celda::vacia();
        c.lineas = vec![vec![corrida_color(texto, None)]];
        c.sombreado = sombreado.map(|s| s.to_string());
        c
    }

    fn tabla_con(celdas: Vec<Celda>) -> Bloque {
        Bloque::Tabla {
            anchos_pt: vec![300.0],
            encabezado: None,
            filas: vec![celdas],
            con_bordes: true,
            bordes_medidos: None,
            titulo: None,
            medidas_fila: vec![],
            relleno_vertical_pt: 0.0,
            x_pt: None,
            sangria_pt: 0.0,
        }
    }

    #[test]
    fn cuadro_banda_campos_duplica_celda() {
        // (v0.48, W4-1) Geometría real de la boleta p.1: el cuadro
        // «CAMPOS FORMATIVOS / CIENTÍFICO / 2do / 3er / PROMEDIO /
        // FINAL» duplica las celdas de la tabla de calificaciones.
        let bloques = vec![(
            tabla_con(vec![
                celda("CAMPOS FORMATIVOS", Some("DBCA86")),
                celda("SABERES Y PENSAMIENTO CIENTÍFICO", None),
                celda("PROMEDIO FINAL DE GRADO", None),
            ]),
            100.0,
        )];
        let c = cuadro(
            &[
                "CAMPOS FORMATIVOS",
                "CIENTÍFICO",
                "2",
                "do",
                "3",
                "er",
                "PROMEDIO ",
                "FINAL",
            ],
            None,
        );
        assert!(cuadro_duplica_celda(&c, &bloques), "la banda duplica las celdas");
    }

    #[test]
    fn cuadro_banda_sin_espacio_duplica_celda() {
        // Segunda exportación de la boleta (pp. 7–12): la celda trae
        // «CAMPOSFORMATIVOS» sin espacio y el cuadro con espacio.
        let bloques = vec![(
            tabla_con(vec![celda("CAMPOSFORMATIVOS", Some("DBCA86"))]),
            100.0,
        )];
        let c = cuadro(&["CAMPOS FORMATIVOS"], None);
        assert!(
            cuadro_duplica_celda(&c, &bloques),
            "el espacio no impide el duplicado"
        );
    }

    #[test]
    fn cuadro_firma_no_duplica_celda() {
        // FIRMA, ASISTENCIAS y FOLIO no viven en celdas: se conservan.
        let bloques = vec![(
            tabla_con(vec![celda("CAMPOS FORMATIVOS", Some("DBCA86"))]),
            100.0,
        )];
        let c = cuadro(&["FIRMA DE LA MADRE O PADRE DE FAMILIA O TUTOR"], None);
        assert!(
            !cuadro_duplica_celda(&c, &bloques),
            "la firma no está en celdas"
        );
    }

    #[test]
    fn cuadro_con_relleno_exige_sombreado_igual() {
        // El cuadro «PROMEDIO» con relleno dorado: la celda
        // «PROMEDIO FINAL DE GRADO» no lleva sombreado, así que el
        // cuadro se conserva (su dorado se perdería); con sombreado
        // dorado en la celda, sí se descarta.
        let sin_fondo = vec![(
            tabla_con(vec![celda("PROMEDIO FINAL DE GRADO", None)]),
            100.0,
        )];
        let c = cuadro(&["PROMEDIO"], Some((219, 202, 134)));
        assert!(
            !cuadro_duplica_celda(&c, &sin_fondo),
            "sin sombreado igual, se conserva"
        );
        let con_fondo = vec![(
            tabla_con(vec![celda("PROMEDIO FINAL DE GRADO", Some("DBCA86"))]),
            100.0,
        )];
        assert!(
            cuadro_duplica_celda(&c, &con_fondo),
            "con sombreado igual, duplica"
        );
    }

    #[test]
    fn cuadro_solo_corto_no_duplica() {
        // Solo corridas de menos de 3 letras: no se puede probar el
        // duplicado y se conserva.
        let bloques = vec![(tabla_con(vec![celda("2do", None)]), 100.0)];
        let c = cuadro(&["2", "do"], None);
        assert!(!cuadro_duplica_celda(&c, &bloques));
    }

    #[test]
    fn dorado_palido_se_oscurece_y_gris_medio_se_conserva() {
        // (v0.48, W4-2) DBCA86 (L=0,59, contraste 1,64:1 sobre
        // blanco) se oscurece; A6A6A6 (L=0,38, 2,4:1) se conserva.
        assert!(es_color_claro((219, 202, 134)), "el dorado es claro");
        assert!(
            !es_color_claro((166, 166, 166)),
            "el gris medio se conserva"
        );
        assert!(es_color_claro((255, 255, 255)), "el blanco sigue claro");
        assert!(
            !es_color_claro((47, 51, 60)),
            "el texto normal no es claro"
        );
    }

    #[test]
    fn verde_y_amarillo_vivos_se_conservan() {
        // (v0.49, W5) Guarda de saturación: un verde puro 00FF00
        // (L=0,72, sat 255) y un amarillo F5E915 (L=0,78, sat 224)
        // son más claros que el dorado DBCA86 (L=0,59) pero su color
        // distingue elementos (GeoTopo: 34 corridas pasaban a negro
        // con el umbral 0,5 solo). El dorado pálido (sat 85) sigue
        // oscureciéndose y el blanco (sat 0) también.
        assert!(!es_color_claro((0, 255, 0)), "el verde puro se conserva");
        assert!(
            !es_color_claro((245, 233, 21)),
            "el amarillo vivo se conserva"
        );
        assert!(es_color_claro((219, 202, 134)), "el dorado sigue claro");
        assert!(es_color_claro((255, 255, 255)), "el blanco sigue claro");
    }

    #[test]
    fn celda_dorada_sin_fondo_se_oscurece() {
        // La celda «PROMEDIO FINAL DE GRADO» de la boleta: texto
        // DBCA86 sin sombreado, sobre blanco.
        let mut c = celda("PROMEDIO FINAL DE GRADO", None);
        c.lineas = vec![vec![corrida_color(
            "PROMEDIO FINAL DE GRADO",
            Some((219, 202, 134)),
        )]];
        let mut bloques = vec![(tabla_con(vec![c]), 100.0)];
        let n = oscurecer_texto_claro_sin_fondo(&mut bloques, &[]);
        assert_eq!(n, 1, "la celda dorada sin fondo se oscurece");
        if let Bloque::Tabla { filas, .. } = &bloques[0].0 {
            assert_eq!(
                filas[0][0].lineas[0][0].color, None,
                "queda en negro"
            );
        } else {
            panic!("se esperaba Tabla");
        }
    }

    #[test]
    fn cuadro_texto_color_de_su_relleno_se_oscurece() {
        // (v0.48, W4-2) Dorado sobre su propio relleno dorado es
        // invisible en el PDF: se oscurece. Blanco sobre dorado y
        // texto oscuro sobre dorado se conservan.
        let mut dorado = cuadro(&["FOLIO"], Some((219, 202, 134)));
        if let Bloque::CuadroTexto { parrafos, .. } = &mut dorado {
            parrafos[0].corridas[0].color = Some((219, 202, 134));
        }
        let mut bloques = vec![(dorado, 100.0)];
        let n = oscurecer_texto_claro_sin_fondo(&mut bloques, &[]);
        assert_eq!(n, 1, "el dorado sobre dorado se oscurece");
        if let Bloque::CuadroTexto { parrafos, .. } = &bloques[0].0 {
            assert_eq!(
                parrafos[0].corridas[0].color, None,
                "queda en negro"
            );
        } else {
            panic!("se esperaba CuadroTexto");
        }
        // Blanco sobre dorado: se conserva.
        let mut blanco = cuadro(&["FOLIO"], Some((219, 202, 134)));
        if let Bloque::CuadroTexto { parrafos, .. } = &mut blanco {
            parrafos[0].corridas[0].color = Some((255, 255, 255));
        }
        let mut bloques = vec![(blanco, 100.0)];
        assert_eq!(
            oscurecer_texto_claro_sin_fondo(&mut bloques, &[]),
            0,
            "el blanco sobre dorado se conserva"
        );
        // Texto oscuro sobre dorado: se conserva.
        let oscuro = cuadro(&["PROMEDIO"], Some((219, 202, 134)));
        let mut bloques = vec![(oscuro, 100.0)];
        assert_eq!(
            oscurecer_texto_claro_sin_fondo(&mut bloques, &[]),
            0,
            "el oscuro sobre dorado se conserva"
        );
    }
}

#[cfg(test)]
mod pruebas_unir_figura_pie {
    use super::*;
    use crate::lineas::Corrida;
    use crate::modelo::Alineacion;

    fn corrida(texto: &str) -> Corrida {
        Corrida {
            texto: texto.to_string(),
            negrita: false,
            cursiva: false,
            subrayado: false,
            tachado: false,
            vert_align: VertAlign::Ninguno,
            resaltado: None,
            tamano: 10.0,
            fuente: String::new(),
            color: None,
            enlace: None,
            enlace_interno: None,
            nota_pie: None,
            campo_formulario: None,
            lang: None,
            espaciado_letra_pt: 0.0,
        }
    }

    fn imagen(y: f32, alto: f32) -> (Bloque, f32) {
        (
            Bloque::Imagen {
                medio: 0,
                ancho_pt: 200.0,
                alto_pt: alto,
                descripcion: None,
                alineacion: Alineacion::Izquierda,
                espacio_antes_pt: 0.0,
                sombreado: None,
                sangria_izquierda_pt: None,
                sangria_derecha_pt: None,
                keep_next: false,
            },
            y,
        )
    }

    fn parrafo(texto: &str, y: f32) -> (Bloque, f32) {
        (
            Bloque::Parrafo {
                corridas: vec![corrida(texto)],
                estilo: Estilo::Normal,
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
                fin: (y, 10.0),
                paso_linea_pt: 0.0,
                borde_inferior: None,
                linea_exacta_panel: false,
            },
            y,
        )
    }

    #[test]
    fn imagen_con_su_pie_lleva_keep_next() {
        // (v0.37) Una imagen seguida de su pie ("Figura 18.1...")
        // justo debajo lleva keepNext para no partirse de él.
        let mut bloques = vec![imagen(400.0, 100.0), parrafo("Figura 18.1. El telescopio", 510.0)];
        assert_eq!(unir_figura_con_pie(&mut bloques), 1);
        assert!(matches!(&bloques[0].0, Bloque::Imagen { keep_next: true, .. }));
    }

    #[test]
    fn imagen_sin_pie_no_se_toca() {
        // (v0.37) Una imagen seguida de cuerpo normal no lleva keepNext.
        let mut bloques = vec![imagen(400.0, 100.0), parrafo("El telescopio mide", 510.0)];
        assert_eq!(unir_figura_con_pie(&mut bloques), 0);
        assert!(matches!(&bloques[0].0, Bloque::Imagen { keep_next: false, .. }));
    }

    #[test]
    fn pie_lejano_no_se_une() {
        // (v0.37) Un pie a más de 60 pt bajo la figura no es de ella.
        let mut bloques = vec![imagen(400.0, 100.0), parrafo("Figura 18.1. El telescopio", 600.0)];
        assert_eq!(unir_figura_con_pie(&mut bloques), 0);
    }
}

#[cfg(test)]
mod pruebas_columnas_n {
    use super::*;
    use crate::reconstruccion_tablas::es_columna_pie;
    use crate::reconstruccion_tablas::es_inicio_pie;
    use crate::reconstruccion_tablas::reapertura_tras_figura;
    use crate::reconstruccion_tablas::texto_en_columnas;
    use crate::pdf_entrada::Fragmento;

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

    fn linea3(y: f32, t1: &str, t2: &str, t3: &str) -> Linea {
        Linea {
            fragmentos: vec![
                fragmento(t1, 53.4, y, 10.3, 150.0),
                fragmento(t2, 230.3, y, 10.3, 150.0),
                fragmento(t3, 407.1, y, 10.3, 150.0),
            ],
            x: 53.4,
            y,
            tamano: 10.3,
            capitular: None,
        }
    }

    /// Página sintética con la geometría del Cosmos p150 (arriba):
    /// 10 renglones en 3 columnas estrechas (x 53/230/407) con
    /// continuación de frase en cada columna.
    fn pagina_tres_columnas() -> Vec<Linea> {
        let textos = [
            ("Por su parte las galaxias", "disparar el proceso de", "tamaño físico del sistema"),
            ("muestran un aspecto muy", "formación estelar en las", "solar y su masa total"),
            ("variado aunque en general", "galaxias irregulares y", "en comparación con otras"),
            ("bastante amorfo y contienen", "las excepciones confirman", "estrellas de la secuencia"),
            ("gas y polvo en cantidades", "la regla general que", "principal que brillan"),
            ("ricas que alimentan la", "ajustan su brillo a la", "con luz propia y"),
            ("formación estelar aunque", "edad de las estrellas", "calientan el polvo que"),
            ("ignoran el proceso y", "y a la interacción con", "las rodea formando un"),
            ("aunque se sabe que a", "las galaxias vecinas que", "disco de acreción muy"),
            ("la interacción con otras", "rompen su equilibrio", "tenue pero visible"),
        ];
        let ys = [86.0, 98.8, 111.7, 124.5, 137.4, 150.3, 163.1, 176.0, 188.8, 201.7];
        textos
            .iter()
            .zip(ys.iter())
            .map(|((a, b, c), &y)| linea3(y, a, b, c))
            .collect()
    }

    #[test]
    fn tres_columnas_dan_seccion_a_tres() {
        // (v0.39) Antes solo 2 columnas se convertían en sección
        // Word; 3 columnas se apilaban a todo lo ancho.
        let lineas = pagina_tres_columnas();
        let mut estado = EstadoListas::default();
        let mut m_inter = Vec::new();
        let mut m_paso = Vec::new();
        let mut m_desp = Vec::new();
        let mut m_desp_lista = Vec::new();
        let mut primera = None;
        let config = Config::default();
        let (bloques, reporte) = reconstruir_pagina(
            &lineas, 612.0, 792.0, &[], &[], &[], &[], &[], (53.0, 51.0, 53.0, 53.0),
            &mut estado, &mut m_inter, &mut m_paso, &mut m_desp, &mut m_desp_lista,
            &mut primera, false, &config, &[],
            &[],
        );
        assert_eq!(reporte.columnas_texto, 1, "la región debe contarse como columnas");
        // El primer bloque abre la sección a 3 columnas; el último
        // la cierra a 1 columna.
        assert!(
            matches!(bloques.first(), Some((Bloque::CambioColumnas { num: 3, .. }, _))),
            "el primer bloque debe abrir 3 columnas, bloques: {:?}",
            bloques.iter().map(|(b, _)| b).collect::<Vec<_>>()
        );
        assert!(
            matches!(bloques.last(), Some((Bloque::CambioColumnas { num: 1, .. }, _))),
            "el último bloque debe cerrar a 1 columna"
        );
        // Tres párrafos (uno por columna) entre el abrir y el cerrar.
        let n_parrafos = bloques
            .iter()
            .filter(|(b, _)| matches!(b, Bloque::Parrafo { .. }))
            .count();
        assert_eq!(n_parrafos, 3, "una columna = un párrafo, bloques: {:?}", bloques.iter().map(|(b, _)| b).collect::<Vec<_>>());
    }

    #[test]
    fn texto_en_columnas_ve_tres() {
        // La detección ya veía 3 columnas en v0.38; este test la
        // fija para que el pase a N columnas no la pierda.
        let lineas = pagina_tres_columnas();
        let usadas = vec![53.4, 230.3, 407.1];
        let soporte = vec![10usize, 10, 10];
        let cols = texto_en_columnas(&lineas, &usadas, &soporte, &[], &Config::default());
        assert!(cols.is_some(), "10 renglones con continuación deben ser columnas");
        assert_eq!(cols.unwrap().len(), 3);
    }

    /// Baselines y = inicio, inicio+paso, ... (n valores).
    fn ys_desde(inicio: f32, n: usize, paso: f32) -> Vec<f32> {
        (0..n).map(|i| inicio + paso * i as f32).collect()
    }

    /// Una columna sintética: una línea por baseline, un fragmento
    /// por línea en x con ese ancho.
    fn columna(x: f32, ys: &[f32], tamano: f32, ancho: f32) -> Vec<Linea> {
        ys.iter()
            .map(|&y| Linea {
                fragmentos: vec![fragmento("texto", x, y, tamano, ancho)],
                x,
                y,
                tamano,
                capitular: None,
            })
            .collect()
    }

    /// Texto de un párrafo (corridas concatenadas).
    fn texto_parrafo(b: &Bloque) -> String {
        match b {
            Bloque::Parrafo { corridas, .. } => {
                corridas.iter().map(|c| c.texto.as_str()).collect()
            }
            _ => String::new(),
        }
    }

    /// Página sintética con la geometría del Cosmos p.202 (v0.42,
    /// punto 3): cuerpo a 1 columna arriba (x 53, y 78–374) y cuerpo
    /// a 2 columnas tras la figura (x 53/230, y 387–541), con el pie
    /// de la Fig 47.3 en columna lateral COMPARTIENDO las 3 primeras
    /// baselines del tramo (x 420): es así como el pie entra en la
    /// región de columnas y veta la sección completa (las líneas de
    /// un solo segmento nunca entran en una región: van al texto
    /// pendiente).
    fn pagina_dos_columnas_tras_figura() -> Vec<Linea> {
        let mut lineas: Vec<Linea> = Vec::new();
        let izq_arriba = [
            "pequeñas fluctuaciones que fueron",
            "creciendo amplificadas por los efectos",
            "de la gravedad hasta dar lugar a las",
            "estructuras actuales.",
            "En la actualidad, la hipótesis",
            "más popular para explicar su origen",
            "entre los cosmólogos alude a",
            "fenómenos cuánticos ocurridos",
            "durante el período de inflación.",
            "Ésta es una época muy temprana",
            "del Universo, poco después del",
            "Big Bang, durante la que todo el",
            "universo se expandió con una",
            "velocidad que aumentaba de manera",
            "exponencial. Durante este proceso,",
            "las fluctuaciones cuánticas",
            "provocaron que algunas partes",
            "del Universo se expandieran a",
            "velocidades ligeramente distintas,",
            "lo que provocó que, una vez detenido",
            "el proceso, algunas regiones",
            "presentaran una densidad",
            "ligeramente mayor que la de su",
        ];
        for (i, t) in izq_arriba.iter().enumerate() {
            let y = 78.6 + 12.9 * i as f32;
            lineas.push(Linea {
                fragmentos: vec![fragmento(t, 53.4, y, 10.3, 160.0)],
                x: 53.4,
                y,
                tamano: 10.3,
                capitular: None,
            });
        }
        // Último renglón de la columna izquierda antes del tramo.
        lineas.push(Linea {
            fragmentos: vec![fragmento("entorno.", 53.4, 374.3, 10.3, 160.0)],
            x: 53.4,
            y: 374.3,
            tamano: 10.3,
            capitular: None,
        });
        // Cuerpo a 2 columnas tras la figura; el pie comparte las 3
        // primeras baselines en la columna lateral.
        let izq = [
            "Por ejemplo, se supone que",
            "cuando el Universo era",
            "aproximadamente mil veces más",
            "pequeño que en nuestra época",
            "—medio millón de años después del",
            "Big Bang, más o menos—, la densidad",
            "de materia en la región del espacio",
            "que ahora contiene la Vía Láctea era",
            "quizá un 0,5% más alta que la de las",
            "regiones adyacentes. Eso provocó que",
            "esta región se expandiera ligeramente",
            "más despacio que el resto del Universo",
            "y que, por tanto, su volumen creciera",
        ];
        let der = [
            "menos que el resto. Así, su",
            "“sobredensidad” siguió",
            "aumentando de manera paulatina.",
            "Cuando el Universo tenía un",
            "tamaño cinco veces más pequeño",
            "que el actual, aproximadamente",
            "1.200 millones de años después del",
            "Big Bang, la región presentaba una",
            "densidad que doblaba la media.",
            "Se cree que fue en este momento",
            "cuando las regiones centrales",
            "de las galaxias como la nuestra",
            "empezaron a formarse.",
        ];
        let pie = [
            "Figura 47.3. Mapa. Distribución en tres",
            "dimensiones de galaxias obtenida a partir",
            "de los datos del proyecto 2dF.",
        ];
        for i in 0..13 {
            let y = 387.1 + 12.9 * i as f32;
            let mut frags = vec![
                fragmento(izq[i], 53.4, y, 10.3, 160.0),
                fragmento(der[i], 230.3, y, 10.3, 140.0),
            ];
            if i < 3 {
                frags.push(fragmento(pie[i], 420.5, y, 8.5, 140.0));
            }
            lineas.push(Linea {
                fragmentos: frags,
                x: 53.4,
                y,
                tamano: 10.3,
                capitular: None,
            });
        }
        lineas.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal));
        lineas
    }

    #[test]
    fn reapertura_tras_figura_caso_p202() {
        // (v0.42, punto 3) Cosmos p.202: 2 columnas fuertes de
        // cuerpo + pie corto en columna lateral → tramo a 2
        // columnas con el hueco medido entre ellas.
        let mut izq = ys_desde(78.6, 23, 12.9);
        izq.push(374.3);
        izq.extend(ys_desde(387.1, 13, 12.9));
        let cols = vec![
            columna(53.4, &izq, 10.3, 160.0),
            columna(230.3, &ys_desde(387.1, 13, 12.9), 10.3, 140.0),
            columna(420.5, &[362.7, 372.9, 383.2], 8.5, 140.0),
        ];
        let r = reapertura_tras_figura(&cols);
        assert!(r.is_some(), "el cuerpo tras la figura es 2 columnas");
        let (fuertes, espacio, y_ini, y_fin) = r.unwrap();
        assert_eq!(fuertes, vec![0, 1], "solo las columnas de cuerpo entran");
        assert!((espacio - 16.9).abs() < 0.1, "hueco medido, espacio={}", espacio);
        assert!((y_ini - 387.1).abs() < 0.1, "el tramo empieza tras la figura");
        assert!((y_fin - 541.9).abs() < 0.1, "el tramo llega al final del cuerpo");
    }

    #[test]
    fn reapertura_tras_figura_excluye_pie_largo() {
        // (v0.42, punto 3, corrección) Cosmos p.22, Fig 3.1: 2
        // columnas fuertes de cuerpo + pie LARGO en columna lateral
        // (13 líneas a 8,5 pt, vano 123 pt: llega al apoyo fuerte) →
        // el pie no es cuerpo: el tramo sigue siendo a 2 columnas
        // con el hueco medido entre las dos de cuerpo, no a 3.
        assert!(es_inicio_pie("Figura 3.1. Filamentos y protuberancias"));
        assert!(!es_inicio_pie("En la figura 3.1 se muestra el Sol"));
        assert!(!es_inicio_pie("Las figuras muestran el Sol"));
        let mut pie: Vec<Linea> = Vec::new();
        for (i, &y) in ys_desde(272.0, 13, 10.3).iter().enumerate() {
            let t = if i == 0 {
                "Figura 3.1. Filamentos y protuberancias en la cromosfera"
            } else {
                "línea del pie de la figura 3.1"
            };
            pie.push(Linea {
                fragmentos: vec![fragmento(t, 419.1, y, 8.5, 140.0)],
                x: 419.1,
                y,
                tamano: 8.5,
                capitular: None,
            });
        }
        assert!(es_columna_pie(&pie), "el pie largo es columna de pie");
        let cols = vec![
            columna(53.4, &ys_desde(79.0, 37, 12.9), 10.3, 160.0),
            columna(230.2, &ys_desde(79.0, 37, 12.9), 10.3, 140.0),
            pie,
        ];
        assert!(
            !es_columna_pie(&cols[0]),
            "el cuerpo no es columna de pie"
        );
        let r = reapertura_tras_figura(&cols);
        assert!(r.is_some(), "el cuerpo tras la figura es 2 columnas");
        let (fuertes, espacio, y_ini, y_fin) = r.unwrap();
        assert_eq!(fuertes, vec![0, 1], "el pie largo no entra: fuertes={:?}", fuertes);
        assert!((espacio - 16.8).abs() < 0.2, "hueco entre cuerpo, espacio={}", espacio);
        assert!((y_ini - 79.0).abs() < 0.1, "el tramo cubre el cuerpo");
        assert!((y_fin - 543.4).abs() < 0.1, "el tramo llega al final del cuerpo");
    }

    #[test]
    fn reapertura_tras_figura_pies_apilados_no_suman_columna() {
        // (v0.42, punto 3, corrección) Cosmos p.86/p.170: dos pies
        // cortos apilados en la misma columna lateral (6+7 líneas,
        // vano 300 pt entre los dos) suman apoyo fuerte si se miran
        // solo las líneas — pero la columna es de pies (primera
        // línea «Figura 18.3. ...», cuerpo pequeño) y no entra.
        let mut pie: Vec<Linea> = Vec::new();
        for (i, &y) in ys_desde(233.0, 6, 10.3).iter().enumerate() {
            let t = if i == 0 { "Figura 18.3. Curioso anillo" } else { "línea del pie 18.3" };
            pie.push(Linea {
                fragmentos: vec![fragmento(t, 417.6, y, 8.5, 140.0)],
                x: 417.6,
                y,
                tamano: 8.5,
                capitular: None,
            });
        }
        for (i, &y) in ys_desde(471.0, 7, 10.3).iter().enumerate() {
            let t = if i == 0 { "Figura 18.4. Tritón" } else { "línea del pie 18.4" };
            pie.push(Linea {
                fragmentos: vec![fragmento(t, 417.6, y, 8.5, 140.0)],
                x: 417.6,
                y,
                tamano: 8.5,
                capitular: None,
            });
        }
        assert!(es_columna_pie(&pie), "dos pies apilados son columna de pie");
        let cols = vec![
            columna(53.4, &ys_desde(79.0, 37, 12.9), 10.3, 160.0),
            columna(230.3, &ys_desde(79.0, 37, 12.9), 10.3, 140.0),
            pie,
        ];
        let (fuertes, _, _, _) = reapertura_tras_figura(&cols).unwrap();
        assert_eq!(fuertes, vec![0, 1], "los pies apilados no entran: fuertes={:?}", fuertes);
    }

    #[test]
    fn reapertura_tras_figura_caso_p201_no_reabre() {
        // (v0.42, punto 3) Cosmos p.201 tras las Fig 47.1/47.2: el
        // cuerpo que sigue es de UNA columna (la derecha); los pies
        // no abren columnas. Nada que reabrir.
        let cols = vec![
            columna(398.4, &ys_desde(194.3, 27, 12.9), 10.3, 160.0),
            columna(398.1, &ys_desde(79.8, 5, 10.3), 8.5, 160.0),
            columna(44.4, &ys_desde(244.1, 4, 10.3), 8.5, 150.0),
        ];
        assert!(
            reapertura_tras_figura(&cols).is_none(),
            "una sola columna de cuerpo no reabre sección"
        );
    }

    #[test]
    fn reapertura_tras_figura_sin_solape_no_reabre() {
        // Dos columnas fuertes pero apiladas (una termina antes de
        // que empiece la otra): no hay tramo común.
        let cols = vec![
            columna(53.4, &ys_desde(80.0, 10, 12.9), 10.3, 160.0),
            columna(230.3, &ys_desde(300.0, 10, 12.9), 10.3, 140.0),
        ];
        assert!(
            reapertura_tras_figura(&cols).is_none(),
            "sin solape no hay tramo a 2 columnas"
        );
    }

    #[test]
    fn reapertura_tras_figura_solape_corto_no_reabre() {
        // Solape de solo 16 pt: demasiado corto para una sección.
        let cols = vec![
            columna(53.4, &ys_desde(80.0, 10, 12.9), 10.3, 160.0),
            columna(230.3, &ys_desde(180.0, 10, 12.9), 10.3, 140.0),
        ];
        assert!(
            reapertura_tras_figura(&cols).is_none(),
            "un solape corto no abre sección"
        );
    }

    #[test]
    fn r25_linea_suelta_con_segmentos_no_es_region_de_tabla() {
        // (v0.62, R25) Una sola línea con varios segmentos no es
        // una región de tabla: es una línea suelta de rótulos (las
        // del apéndice de OmniDocBench, 40 de las 46 degradadas).
        // Antes contaba como «región degradada»; ahora sale como
        // párrafo normal sin contar y sin tabla.
        let lineas = vec![
            Linea {
                fragmentos: vec![fragmento(
                    "Cuerpo antes de la línea suelta.",
                    53.4,
                    100.0,
                    10.3,
                    200.0,
                )],
                x: 53.4,
                y: 100.0,
                tamano: 10.3,
                capitular: None,
            },
            Linea {
                fragmentos: vec![
                    fragmento("Rótulo uno", 53.4, 120.0, 8.0, 70.0),
                    fragmento("Rótulo dos", 300.0, 120.0, 8.0, 70.0),
                ],
                x: 53.4,
                y: 120.0,
                tamano: 8.0,
                capitular: None,
            },
        ];
        let mut estado = EstadoListas::default();
        let mut m_inter = Vec::new();
        let mut m_paso = Vec::new();
        let mut m_desp = Vec::new();
        let mut m_desp_lista = Vec::new();
        let mut primera = None;
        let config = Config::default();
        let (bloques, reporte) = reconstruir_pagina(
            &lineas, 612.0, 792.0, &[], &[], &[], &[], &[], (53.0, 51.0, 53.0, 53.0),
            &mut estado, &mut m_inter, &mut m_paso, &mut m_desp, &mut m_desp_lista,
            &mut primera, false, &config, &[],
            &[],
        );
        assert_eq!(
            reporte.regiones_degradadas, 0,
            "la línea suelta no debe contar como degradada"
        );
        assert!(
            !bloques
                .iter()
                .any(|(b, _)| matches!(b, Bloque::Tabla { .. })),
            "no debe haber tabla, bloques: {:?}",
            bloques.iter().map(|(b, _)| b).collect::<Vec<_>>()
        );
        assert!(
            bloques
                .iter()
                .any(|(b, _)| texto_parrafo(b).contains("Rótulo uno")),
            "la línea suelta debe salir como párrafo"
        );
    }

    #[test]
    fn cuerpo_tras_figura_vuelve_a_dos_columnas() {
        // (v0.42, punto 3) Extremo a extremo con la geometría del
        // Cosmos p.202: la región se vetaba por el pie corto y el
        // cuerpo salía apilado a 1 columna; ahora el tramo tras la
        // figura sale en sección a 2 columnas y el pie queda fuera.
        let lineas = pagina_dos_columnas_tras_figura();
        let mut estado = EstadoListas::default();
        let mut m_inter = Vec::new();
        let mut m_paso = Vec::new();
        let mut m_desp = Vec::new();
        let mut m_desp_lista = Vec::new();
        let mut primera = None;
        let config = Config::default();
        let (bloques, reporte) = reconstruir_pagina(
            &lineas, 612.0, 792.0, &[], &[], &[], &[], &[], (53.0, 51.0, 53.0, 53.0),
            &mut estado, &mut m_inter, &mut m_paso, &mut m_desp, &mut m_desp_lista,
            &mut primera, false, &config, &[],
            &[],
        );
        assert_eq!(reporte.columnas_texto, 1, "la región debe contarse como columnas");
        // (v0.59, R6) El último renglón del cuerpo de arriba
        // ("entorno.") ya no se aparta como candidato a título: es
        // la continuación de su párrafo (mismo tamaño, paso normal,
        // misma x) y queda dentro de él; antes salía como párrafo
        // suelto antes de la región.
        assert_eq!(bloques.len(), 6, "cuerpo arriba (1 párrafo), abrir, 2 párrafos de cuerpo, cerrar, pie: {:?}", bloques.iter().map(|(b, _)| b).collect::<Vec<_>>());
        assert!(
            texto_parrafo(&bloques[0].0).starts_with("pequeñas fluctuaciones"),
            "antes del tramo: cuerpo a 1 columna, texto={:?}",
            texto_parrafo(&bloques[0].0)
        );
        assert!(
            texto_parrafo(&bloques[0].0).ends_with("entorno."),
            "el último renglón queda en su párrafo, texto={:?}",
            texto_parrafo(&bloques[0].0)
        );
        assert!(
            matches!(bloques[1].0, Bloque::CambioColumnas { num: 2, .. }),
            "el segundo bloque debe abrir 2 columnas"
        );
        assert!(
            texto_parrafo(&bloques[2].0).starts_with("Por ejemplo"),
            "primer párrafo del tramo: columna izquierda, texto={:?}",
            texto_parrafo(&bloques[2].0)
        );
        assert!(
            texto_parrafo(&bloques[3].0).starts_with("menos que el resto"),
            "segundo párrafo del tramo: columna derecha, texto={:?}",
            texto_parrafo(&bloques[3].0)
        );
        assert!(
            matches!(bloques[4].0, Bloque::CambioColumnas { num: 1, .. }),
            "tras el tramo se vuelve a 1 columna"
        );
        assert!(
            texto_parrafo(&bloques[5].0).starts_with("Figura 47.3"),
            "el pie queda fuera de la sección, texto={:?}",
            texto_parrafo(&bloques[5].0)
        );
    }

    /// Página sintética con la geometría del Cosmos p.22 (v0.42,
    /// punto 3, corrección): cuerpo a 2 columnas TODA la página (30
    /// renglones por columna, x 53/230, y 79–453) con el pie largo
    /// de la Fig 3.1 en columna lateral (9 líneas a 8,5 pt, x 419,
    /// y 208–311): el pie llega al apoyo fuerte (9 baselines, vano
    /// 103 pt) pero es solo el 30% de la columna más larga, así que
    /// la sección completa se veta y solo queda la reapertura. Sin
    /// la corrección la reapertura abriría a 3 columnas y se
    /// cerraría sobre el propio pie; con ella el tramo es a 2 y el
    /// pie queda fuera. Los renglones de cuerpo son los reales de
    /// la p.22 (repetidos dos veces para llegar a 30).
    fn pagina_dos_columnas_pie_largo() -> Vec<Linea> {
        let izq = [
            "que permiten la fusión del hidrógeno",
            "(hasta 15 millones de grados y 150 kg/l,",
            "diez veces la densidad del plomo),",
            "limita con la zona radiativa, que abarca",
            "el siguiente 45% del radio solar y se",
            "caracteriza por el modo en que se",
            "transporta la energía: los fotones,",
            "o partículas de luz, tras chocarse",
            "insistentemente con los apretadísimos",
            "átomos que constituyen el material",
            "estelar, consiguen acarrear su contenido",
            "energético hasta la zona convectiva, que",
            "se extiende casi hasta la superficie. Aquí",
            "el movimiento de los gases toma el",
            "relevo en el transporte de energía: el",
        ];
        let der = [
            "estructuras muy características, como",
            "gránulos y manchas. En tanto que los",
            "primeros se deben a la “ebullición” del",
            "gas ya mencionada, las manchas son",
            "zonas más frías, de unos 4.000ºC, que",
            "vemos oscuras en comparación con sus",
            "alrededores.",
            "Casi totalmente transparente, la",
            "cromosfera se encuentra justo por",
            "encima de la fotosfera. Las imágenes",
            "que se han obtenido de esta región han",
            "sido tomadas durante el principio y el",
            "final los eclipses del Sol totales, en los",
            "que aparece como un anillo rojizo, o",
            "con filtros muy específicos. Dichas",
        ];
        let pie = [
            "Figura 3.1. Filamentos y protuberancias en la cromosfera",
            "línea del pie de la figura 3.1, que sigue en",
            "la columna lateral y que en el caso real",
            "describe densas nubes de material más frío",
            "que quedan suspendidas sobre la superficie",
            "siguiendo los bucles del campo magnético",
            "y que se ven oscuras en el disco solar",
            "y brillantes en el limbo del Sol",
            "como protuberancias enrojecidas.",
        ];
        let mut lineas: Vec<Linea> = Vec::new();
        for i in 0..30 {
            let y = 79.0 + 12.9 * i as f32;
            let mut frags = vec![
                fragmento(izq[i % 15], 53.4, y, 10.3, 160.0),
                fragmento(der[i % 15], 230.3, y, 10.3, 140.0),
            ];
            if (10..19).contains(&i) {
                frags.push(fragmento(pie[i - 10], 419.1, y, 8.5, 140.0));
            }
            lineas.push(Linea {
                fragmentos: frags,
                x: 53.4,
                y,
                tamano: 10.3,
                capitular: None,
            });
        }
        lineas
    }

    #[test]
    fn cuerpo_dos_columnas_pie_largo_no_abre_tercera_columna() {
        // (v0.42, punto 3, corrección) Extremo a extremo con la
        // geometría del Cosmos p.22: la región se veta por el pie
        // largo (30% de la columna más larga) y la reapertura debe
        // abrir el cuerpo a 2 columnas, no a 3, y dejar el pie
        // fuera de la sección.
        let lineas = pagina_dos_columnas_pie_largo();
        let mut estado = EstadoListas::default();
        let mut m_inter = Vec::new();
        let mut m_paso = Vec::new();
        let mut m_desp = Vec::new();
        let mut m_desp_lista = Vec::new();
        let mut primera = None;
        let config = Config::default();
        let (bloques, reporte) = reconstruir_pagina(
            &lineas, 612.0, 792.0, &[], &[], &[], &[], &[], (53.0, 51.0, 53.0, 53.0),
            &mut estado, &mut m_inter, &mut m_paso, &mut m_desp, &mut m_desp_lista,
            &mut primera, false, &config, &[],
            &[],
        );
        assert_eq!(reporte.columnas_texto, 1, "la región debe contarse como columnas");
        assert_eq!(bloques.len(), 5, "abrir, 2 párrafos de cuerpo, cerrar, pie: {:?}", bloques.iter().map(|(b, _)| b).collect::<Vec<_>>());
        assert!(
            matches!(bloques[0].0, Bloque::CambioColumnas { num: 2, .. }),
            "el primer bloque debe abrir 2 columnas, no 3: {:?}",
            bloques[0].0
        );
        assert!(
            texto_parrafo(&bloques[1].0).starts_with("que permiten la fusión"),
            "primer párrafo del tramo: columna izquierda, texto={:?}",
            texto_parrafo(&bloques[1].0)
        );
        assert!(
            texto_parrafo(&bloques[2].0).starts_with("estructuras muy características"),
            "segundo párrafo del tramo: columna derecha, texto={:?}",
            texto_parrafo(&bloques[2].0)
        );
        assert!(
            matches!(bloques[3].0, Bloque::CambioColumnas { num: 1, .. }),
            "tras el tramo se vuelve a 1 columna"
        );
        assert!(
            texto_parrafo(&bloques[4].0).starts_with("Figura 3.1"),
            "el pie largo queda fuera de la sección, texto={:?}",
            texto_parrafo(&bloques[4].0)
        );
    }

    #[test]
    fn cuerpo_una_columna_tras_figura_no_reabre() {
        // (v0.42, punto 3) Extremo a extremo con la geometría del
        // Cosmos p.201: cuerpo a 1 columna tras las figuras + pies
        // en columnas laterales → ninguna sección a 2 columnas.
        let mut lineas: Vec<Linea> = Vec::new();
        for (i, t) in [
            "Figura 47.2. Evolución. Las fluctuaciones de",
            "temperatura existentes en el Universo primitivo",
            "dieron lugar a las grandes estructuras",
            "galácticas que observamos hoy día.",
            "Fuente: NASA.",
        ]
        .iter()
        .enumerate()
        {
            let y = 79.8 + 10.3 * i as f32;
            lineas.push(Linea {
                fragmentos: vec![fragmento(t, 398.1, y, 8.5, 160.0)],
                x: 398.1,
                y,
                tamano: 8.5,
                capitular: None,
            });
        }
        for (i, t) in [
            "con paredes y filamentos que rodean",
            "vacíos desprovistos de galaxias. En los",
            "nodos de dicha distribución se sitúan",
            "las grandes concentraciones de galaxias,",
            "como el supercúmulo local o el Gran",
            "Atractor.",
        ]
        .iter()
        .enumerate()
        {
            let y = 194.3 + 12.9 * i as f32;
            lineas.push(Linea {
                fragmentos: vec![fragmento(t, 398.4, y, 10.3, 160.0)],
                x: 398.4,
                y,
                tamano: 10.3,
                capitular: None,
            });
        }
        for (i, t) in [
            "Figura 47.1. A gran escala. La distribución de",
            "galaxias en el Universo dibuja una estructura",
            "de filamentos y vacíos. Fuente: Universidad",
            "de Kentucky.",
        ]
        .iter()
        .enumerate()
        {
            let y = 244.1 + 10.3 * i as f32;
            lineas.push(Linea {
                fragmentos: vec![fragmento(t, 44.4, y, 8.5, 150.0)],
                x: 44.4,
                y,
                tamano: 8.5,
                capitular: None,
            });
        }
        for i in 0..20 {
            let y = 296.1 + 12.9 * i as f32;
            lineas.push(Linea {
                fragmentos: vec![fragmento("cuerpo que continúa en la derecha", 398.4, y, 10.3, 160.0)],
                x: 398.4,
                y,
                tamano: 10.3,
                capitular: None,
            });
        }
        lineas.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal));
        let mut estado = EstadoListas::default();
        let mut m_inter = Vec::new();
        let mut m_paso = Vec::new();
        let mut m_desp = Vec::new();
        let mut m_desp_lista = Vec::new();
        let mut primera = None;
        let config = Config::default();
        let (bloques, _reporte) = reconstruir_pagina(
            &lineas, 612.0, 792.0, &[], &[], &[], &[], &[], (53.0, 51.0, 53.0, 53.0),
            &mut estado, &mut m_inter, &mut m_paso, &mut m_desp, &mut m_desp_lista,
            &mut primera, false, &config, &[],
            &[],
        );
        assert!(
            !bloques.iter().any(|(b, _)| matches!(
                b,
                Bloque::CambioColumnas { num: 2, .. }
            )),
            "el cuerpo a 1 columna no abre sección a 2, bloques: {:?}",
            bloques.iter().map(|(b, _)| b).collect::<Vec<_>>()
        );
    }
}

#[cfg(test)]
mod pruebas_cuadro_columnas {
    use super::*;
    use crate::reconstruccion_tablas::{lineas_dentro_rect, ordenar_lineas_cuadro};
    use crate::pdf_entrada::Fragmento;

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

    /// Cuerpo del cuadro «Investigación» (Cosmos p150, simplificado):
    /// título + 7 renglones a dos columnas (x 53/230), 7.7 pt.
    fn lineas_cuadro() -> Vec<Linea> {
        let mut v = vec![Linea {
            fragmentos: vec![fragmento("Investigación", 60.0, 240.3, 12.0, 80.0)],
            x: 60.0,
            y: 240.3,
            tamano: 12.0,
            capitular: None,
        }];
        let ys = [282.2, 292.5, 302.8, 313.1, 323.4, 333.7, 344.0];
        let izq = [
            "los estudios recientes",
            "muestran que las galaxias",
            "enanas forman estrellas",
            "a un ritmo constante y",
            "disparan su formación",
            "estelar cuando chocan",
            "con otras galaxias y",
        ];
        let der = [
            "el polvo que las rodea",
            "se calienta con la luz",
            "de las estrellas jóvenes",
            "y brilla en infrarrojo",
            "mientras el gas frío",
            "alimenta nuevos brotes",
            "de formación estelar",
        ];
        for (i, &y) in ys.iter().enumerate() {
            v.push(Linea {
                fragmentos: vec![
                    fragmento(izq[i], 60.0, y, 7.7, 150.0),
                    fragmento(der[i], 240.0, y, 7.7, 150.0),
                ],
                x: 60.0,
                y,
                tamano: 7.7,
                capitular: None,
            });
        }
        v
    }

    #[test]
    fn dentro_rect_acepta_linea_dos_segmentos() {
        // (v0.39) Antes solo entraban líneas de un segmento y el
        // cuerpo del cuadro quedaba fuera.
        let lineas = lineas_cuadro();
        let dentro = lineas_dentro_rect(&lineas, 52.5, 224.5, 568.3, 373.2, 2.0);
        assert_eq!(dentro.len(), 8, "título + 7 renglones dentro del cuadro");
    }

    #[test]
    fn dentro_rect_rechaza_linea_a_caballo() {
        // Una línea con un fragmento fuera del rectángulo sigue fuera:
        // es una fila que continúa fuera, no texto del cuadro.
        let mut lineas = lineas_cuadro();
        lineas.push(Linea {
            fragmentos: vec![
                fragmento("dentro", 60.0, 360.0, 7.7, 40.0),
                fragmento("fuera", 600.0, 360.0, 7.7, 40.0),
            ],
            x: 60.0,
            y: 360.0,
            tamano: 7.7,
            capitular: None,
        });
        let dentro = lineas_dentro_rect(&lineas, 52.5, 224.5, 568.3, 373.2, 2.0);
        assert_eq!(dentro.len(), 8, "la línea a caballo no entra en el cuadro");
    }

    #[test]
    fn ordenar_cuadro_ordena_por_columna() {
        // (v0.39) El cuerpo sale por columna (título, izquierda,
        // derecha) y no por renglón (izquierda derecha alternadas).
        let lineas = lineas_cuadro();
        let ordenadas = ordenar_lineas_cuadro(&lineas, &Config::default());
        assert_eq!(ordenadas.len(), 15, "1 título + 7 izq + 7 der, partidas por segmento");
        assert!(ordenadas.iter().all(|l| segmentos_de_linea(l, Config::default().hueco_segmento_min_pt).len() == 1));
        assert_eq!(ordenadas[0].fragmentos[0].texto, "Investigación");
        assert_eq!(ordenadas[1].fragmentos[0].texto, "los estudios recientes");
        assert_eq!(ordenadas[7].fragmentos[0].texto, "con otras galaxias y");
        assert_eq!(ordenadas[8].fragmentos[0].texto, "el polvo que las rodea");
        assert_eq!(ordenadas[14].fragmentos[0].texto, "de formación estelar");
    }

    #[test]
    fn ordenar_cuadro_sin_flujo_solo_un_segmento() {
        // Sin continuación de frase (una tabla sin bordes), las líneas
        // de varios segmentos no entran: solo las de un segmento.
        let mut lineas = vec![Linea {
            fragmentos: vec![fragmento("Título", 60.0, 240.3, 12.0, 80.0)],
            x: 60.0,
            y: 240.3,
            tamano: 12.0,
            capitular: None,
        }];
        for i in 0..7 {
            let y = 282.2 + i as f32 * 10.3;
            lineas.push(Linea {
                fragmentos: vec![
                    fragmento("Dato 1.", 60.0, y, 7.7, 40.0),
                    fragmento("Dato 2.", 240.0, y, 7.7, 40.0),
                ],
                x: 60.0,
                y,
                tamano: 7.7,
                capitular: None,
            });
        }
        let ordenadas = ordenar_lineas_cuadro(&lineas, &Config::default());
        assert_eq!(ordenadas.len(), 1, "solo el título de un segmento");
        assert_eq!(ordenadas[0].fragmentos[0].texto, "Título");
    }
}

#[cfg(test)]
mod pruebas_unir_pie_partido {
    use super::*;
    use crate::lineas::Corrida;

    fn corrida(texto: &str) -> Corrida {
        Corrida {
            texto: texto.to_string(),
            negrita: false,
            cursiva: false,
            subrayado: false,
            tachado: false,
            vert_align: VertAlign::Ninguno,
            resaltado: None,
            tamano: 7.2,
            fuente: String::new(),
            color: None,
            enlace: None,
            enlace_interno: None,
            nota_pie: None,
            campo_formulario: None,
            lang: None,
            espaciado_letra_pt: 0.0,
        }
    }

    fn parrafo(texto: &str, y: f32, keep_next: bool, despues: f32) -> (Bloque, f32) {
        (
            Bloque::Parrafo {
                corridas: vec![corrida(texto)],
                estilo: Estilo::Normal,
                lista: None,
                espacio_antes_pt: 0.0,
                espacio_despues_pt: despues,
                centrado: false,
                justificado: false,
                colgante_pt: 0.0,
                sangria_derecha_pt: None,
                alineacion_derecha: false,
                sombreado: None,
                capitular: None,
                sangria_izquierda_pt: None,
                keep_next,
                titulo_por_rol: false,
                fin: (y, 7.2),
                paso_linea_pt: 0.0,
                borde_inferior: None,
                linea_exacta_panel: false,
            },
            y,
        )
    }

    fn cambio_columnas(num: u32, y: f32) -> (Bloque, f32) {
        (
            Bloque::CambioColumnas {
                num,
                espacio_pt: 18.0,
                ancho_pt: 612.0,
                alto_pt: 792.0,
                minimo: false,
            },
            y,
        )
    }

    fn texto(b: &Bloque) -> String {
        match b {
            Bloque::Parrafo { corridas, .. } => {
                corridas.iter().map(|c| c.texto.as_str()).collect()
            }
            _ => String::new(),
        }
    }

    #[test]
    fn fig_12_une_sus_dos_mitades() {
        // (v0.39) Caso real del Cosmos: pie partido por las etiquetas
        // de la foto, con las etiquetas entre medias.
        let mut bloques = vec![
            parrafo("Figura 1.2. La galaxia activa Centaurus A o NGC 5128: la imagen del óptico muestra la nube de polvo que cubre la galaxia, mientras que en el", 20.0, false, 0.0),
            parrafo("Rayos X (NASA/CXC/SAO) Óptico (AURA/NOAO/NSF)", 41.0, true, 12.0),
            parrafo("infrarrojo podemos distinguir las estrellas que hay tras dicha nube.", 46.0, false, 12.0),
        ];
        assert_eq!(unir_pie_partido(&mut bloques), 1);
        assert_eq!(bloques.len(), 2, "pie unido + etiquetas");
        assert!(texto(&bloques[0].0).contains("en el infrarrojo podemos distinguir"));
        assert!(texto(&bloques[1].0).contains("Rayos X"));
        // El después del pie entero es el de su última parte.
        assert!(matches!(&bloques[0].0, Bloque::Parrafo { espacio_despues_pt, .. } if (*espacio_despues_pt - 12.0).abs() < 0.01));
    }

    #[test]
    fn no_une_si_la_primera_termina_en_punto() {
        let mut bloques = vec![
            parrafo("Figura 1.2. La galaxia activa Centaurus A.", 20.0, false, 0.0),
            parrafo("infrarrojo podemos distinguir las estrellas.", 46.0, false, 12.0),
        ];
        assert_eq!(unir_pie_partido(&mut bloques), 0);
        assert_eq!(bloques.len(), 2);
    }

    #[test]
    fn no_une_si_la_segunda_empieza_en_mayuscula() {
        let mut bloques = vec![
            parrafo("Figura 1.2. La galaxia activa Centaurus A o NGC 5128: la imagen del óptico muestra la nube", 20.0, false, 0.0),
            parrafo("Infrarrojo podemos distinguir las estrellas.", 46.0, false, 12.0),
        ];
        assert_eq!(unir_pie_partido(&mut bloques), 0);
    }

    #[test]
    fn no_une_dos_pies_distintos() {
        let mut bloques = vec![
            parrafo("Figura 1.2. La galaxia activa Centaurus A o NGC 5128: la imagen del óptico muestra la nube", 20.0, false, 0.0),
            parrafo("Figura 1.3. La radiación electromagnética se puede representar", 46.0, false, 12.0),
        ];
        assert_eq!(unir_pie_partido(&mut bloques), 0);
    }

    #[test]
    fn no_une_si_hay_cuerpo_entre_medias() {
        let mut bloques = vec![
            parrafo("Figura 1.2. La galaxia activa Centaurus A o NGC 5128: la imagen del óptico muestra la nube", 20.0, false, 0.0),
            parrafo("El telescopio mide la luz que no vemos", 41.0, false, 6.0),
            parrafo("infrarrojo podemos distinguir las estrellas.", 60.0, false, 12.0),
        ];
        assert_eq!(unir_pie_partido(&mut bloques), 0);
    }

    #[test]
    fn une_a_traves_de_cuerpo_de_otro_tamano() {
        // (v0.43, Trabajador B) Fig 47.3 del Cosmos: entre las dos
        // mitades del pie (7 pt) se intercala cuerpo de 10 pt de la
        // columna vecina. El cuerpo de otro tamaño no corta la
        // búsqueda y el pie se une (el de mismo tamaño sí la corta:
        // ver no_une_si_hay_cuerpo_entre_medias).
        let mut medio = parrafo(
            "menos que el resto. Así, su sobredensidad siguió aumentando.",
            41.0,
            false,
            6.0,
        );
        if let Bloque::Parrafo { corridas, .. } = &mut medio.0 {
            for c in corridas.iter_mut() {
                c.tamano = 10.0;
            }
        }
        let mut bloques = vec![
            parrafo("Figura 47.3. Mapa. Distribución en tres", 20.0, false, 0.0),
            medio,
            parrafo(
                "dimensiones de galaxias obtenida a partir de los datos del proyecto 2dF.",
                60.0,
                false,
                12.0,
            ),
        ];
        assert_eq!(unir_pie_partido(&mut bloques), 1);
        assert_eq!(bloques.len(), 2);
        assert!(texto(&bloques[0].0).contains("en tres dimensiones"));
    }

    #[test]
    fn une_a_traves_de_cambio_de_seccion() {
        // (v0.39) El pie también se partía por un cambio de sección
        // en medio del pie, sin etiquetas entre medias.
        let mut bloques = vec![
            parrafo("Tabla 2.1. Valores medidos en el laboratorio durante", 20.0, false, 0.0),
            cambio_columnas(2, 30.0),
            parrafo("la segunda semana del experimento.", 32.0, false, 6.0),
        ];
        assert_eq!(unir_pie_partido(&mut bloques), 1);
        assert_eq!(bloques.len(), 2, "pie unido + cambio de sección");
        assert!(texto(&bloques[0].0).contains("durante la segunda semana"));
    }

    #[test]
    fn une_pegando_tras_guion() {
        let mut bloques = vec![
            parrafo("Figura 1.2. La galaxia activa Centaurus A o NGC 5128: la imagen del óptico muestra la nube de polvo que cubre la galaxia, mientras que en el infrar-", 20.0, false, 0.0),
            parrafo("rojo podemos distinguir las estrellas.", 46.0, false, 12.0),
        ];
        assert_eq!(unir_pie_partido(&mut bloques), 1);
        assert!(texto(&bloques[0].0).contains("en el infrarrojo podemos"));
    }
}

#[cfg(test)]
mod pruebas_columnas_flujo {
    use super::*;
    use crate::pdf_entrada::Fragmento;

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

    /// Página como el Cosmos p20: cuerpo a 2 columnas (10 renglones)
    /// + pie de figura de 2 líneas en la columna lateral (x 407).
    fn pagina_cuerpo_mas_pie() -> Vec<Linea> {
        let mut v = Vec::new();
        for i in 0..10 {
            let y = 201.7 + i as f32 * 12.9;
            v.push(Linea {
                fragmentos: vec![
                    fragmento("el cuerpo sigue en la izquierda", 53.4, y, 10.3, 150.0),
                    fragmento("y continúa en la derecha", 230.2, y, 10.3, 150.0),
                ],
                x: 53.4,
                y,
                tamano: 10.3,
                capitular: None,
            });
        }
        // El pie, entremezclado en y con el cuerpo (2 líneas).
        for (k, y) in [250.0, 260.0].iter().enumerate() {
            v.push(Linea {
                fragmentos: vec![fragmento(
                    if k == 0 { "Figura 2.4. Concepción artística" } else { "de la formación de planetas" },
                    406.9,
                    *y,
                    7.2,
                    160.0,
                )],
                x: 406.9,
                y: *y,
                tamano: 7.2,
                capitular: None,
            });
        }
        v.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap());
        v
    }

    #[test]
    fn pie_corto_no_hace_tres_columnas() {
        // (v0.39) 2 columnas de cuerpo + 1 columna extraña de 2 líneas
        // no es una sección a 3 columnas: el pie no es cuerpo.
        let lineas = pagina_cuerpo_mas_pie();
        let mut estado = EstadoListas::default();
        let mut m_inter = Vec::new();
        let mut m_paso = Vec::new();
        let mut m_desp = Vec::new();
        let mut m_desp_lista = Vec::new();
        let mut primera = None;
        let config = Config::default();
        let (bloques, _) = reconstruir_pagina(
            &lineas, 612.0, 792.0, &[], &[], &[], &[], &[], (53.0, 51.0, 53.0, 53.0),
            &mut estado, &mut m_inter, &mut m_paso, &mut m_desp, &mut m_desp_lista,
            &mut primera, false, &config, &[],
            &[],
        );
        let hay_tres = bloques.iter().any(|(b, _)| {
            matches!(b, Bloque::CambioColumnas { num: 3, .. })
        });
        assert!(!hay_tres, "el pie corto no debe abrir 3 columnas: {:?}", bloques.iter().map(|(b, _)| b).collect::<Vec<_>>());
        // El pie sigue estando como párrafo propio.
        let textos: Vec<String> = bloques
            .iter()
            .filter_map(|(b, _)| match b {
                Bloque::Parrafo { corridas, .. } => {
                    Some(corridas.iter().map(|c| c.texto.as_str()).collect())
                }
                _ => None,
            })
            .collect();
        assert!(textos.iter().any(|t| t.contains("Figura 2.4")), "el pie debe conservarse: {:?}", textos);
    }

    #[test]
    fn todas_con_flujo_exige_40_por_ciento() {
        // 10, 10, 2 líneas: la tercera no lleva flujo.
        let cols: Vec<Vec<Linea>> = vec![vec![Linea {
            fragmentos: vec![],
            x: 0.0,
            y: 0.0,
            tamano: 10.0,
            capitular: None,
        }; 10]; 2]
        .into_iter()
        .chain(std::iter::once(vec![Linea {
            fragmentos: vec![],
            x: 0.0,
            y: 0.0,
            tamano: 10.0,
            capitular: None,
        }; 2]))
        .collect();
        assert!(!todas_columnas_con_flujo(&cols));
        let cols2: Vec<Vec<Linea>> = vec![vec![Linea {
            fragmentos: vec![],
            x: 0.0,
            y: 0.0,
            tamano: 10.0,
            capitular: None,
        }; 10]; 3];
        assert!(todas_columnas_con_flujo(&cols2));
    }
}

#[cfg(test)]
mod pruebas_titulo_relativo {
    use super::*;
    use crate::reconstruccion_parrafos::parrafo_de_lineas;
    use crate::estructura::RolEstructura;
    use crate::pdf_entrada::Fragmento;

    fn fragmento(texto: &str, tamano: f32, negrita: bool) -> Fragmento {
        Fragmento {
            texto: texto.to_string(),
            x: 53.4,
            y: 100.0,
            tamano,
            negrita,
            cursiva: false,
            ancho: 300.0,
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

    fn linea(texto: &str, tamano: f32, negrita: bool) -> Linea {
        Linea {
            fragmentos: vec![fragmento(texto, tamano, negrita)],
            x: 53.4,
            y: 100.0,
            tamano,
            capitular: None,
        }
    }

    /// Línea a una altura dada (para el modal: los renglones de un
    /// pie son consecutivos en y dentro de su columna).
    fn linea_en(texto: &str, tamano: f32, negrita: bool, y: f32) -> Linea {
        let mut l = linea(texto, tamano, negrita);
        l.y = y;
        l.fragmentos[0].y = y;
        l
    }

    fn estilo_de(lineas: &[Linea], tam_cuerpo: f32) -> Estilo {
        let b = parrafo_de_lineas(
            lineas, None, 306.0, &[], &[], &[], (53.0, 51.0, 53.0, 53.0),
            &Config::default(), tam_cuerpo,
        );
        match b {
            Bloque::Parrafo { estilo, .. } => estilo,
            _ => panic!("se esperaba un párrafo"),
        }
    }

    #[test]
    fn cuerpo_de_diapositiva_no_es_titulo() {
        // (v0.39) El defecto de evolución: cuerpo a 32 pt sobre cuerpo
        // de 32 pt salía Heading 1. Ahora es Normal.
        let ls = [linea("La evolución biológica es el proceso continuo de transformación", 32.0, false)];
        assert_eq!(estilo_de(&ls, 32.0), Estilo::Normal);
        let ls = [linea("Flujo génico: transferencia del material genético entre poblaciones.", 28.0, false)];
        assert_eq!(estilo_de(&ls, 28.0), Estilo::Normal);
    }

    #[test]
    fn titulo_relativo_por_ratio() {
        // 44 pt sobre cuerpo de 32 pt (1.375×) es H2; sobre cuerpo
        // de 24 pt (1.83×) es H1.
        let ls = [linea("DEFINICIÓN", 44.0, false)];
        assert_eq!(estilo_de(&ls, 32.0), Estilo::Titulo2);
        assert_eq!(estilo_de(&ls, 24.0), Estilo::Titulo1);
        // Título de capítulo del Cosmos: 28.3 sobre 10.3 (2.75×) es H1.
        let ls = [linea("El universo", 28.3, false)];
        assert_eq!(estilo_de(&ls, 10.3), Estilo::Titulo1);
        // Sección a 13 pt sobre 10.3 (1.26×) es H2.
        let ls = [linea("La expansión", 13.0, false)];
        assert_eq!(estilo_de(&ls, 10.3), Estilo::Titulo2);
        // Cuerpo a 12 pt sobre 10.3 (1.17×) es Normal.
        let ls = [linea("Texto de cuerpo algo grande", 12.0, false)];
        assert_eq!(estilo_de(&ls, 10.3), Estilo::Normal);
    }

    #[test]
    fn parrafo_largo_no_sube_a_titulo_por_tamano() {
        // (v0.42, punto 7) El Cosmos mezcla dos cuerpos (AGaramond
        // 10.29 pt y Frutiger 8.23 pt): en un grupo dominado por el
        // cuerpo pequeño, un párrafo de cuerpo grande (10.29 = 1.29×
        // el modal 8) subía a H2. Un párrafo LARGO en ambas medidas
        // (>2 líneas Y >10 palabras) es texto corrido, no un título,
        // por grande que parezca junto al modal.
        let ls = [
            linea("La gran sorpresa que aportó Mariner 10 fue el descubrimiento del campo", 10.29, false),
            linea("magnético de Mercurio que, aunque mucho más débil, presenta la misma", 10.29, false),
            linea("interacción con el viento solar que el terrestre. En la Tierra, el campo", 10.29, false),
            linea("magnético es consecuencia del movimiento del material líquido de las", 10.29, false),
            linea("regiones externas del núcleo, pero el caso de Mercurio desconcierta", 10.29, false),
            linea("porque, dado su tamaño, su núcleo debió de haberse solidificado hace", 10.29, false),
        ];
        assert_eq!(estilo_de(&ls, 8.0), Estilo::Normal);
        // Pero un título CORTO al mismo ratio sí sube («Investigación»,
        // 1 línea, 1 palabra, 10.29 sobre modal 8): la guarda es la
        // forma, no el tamaño.
        let ls = [linea("Investigación", 10.29, false)];
        assert_eq!(estilo_de(&ls, 8.0), Estilo::Titulo2);
        // Y un título de 3 líneas con pocas palabras también se
        // conserva («La Relatividad Especial y General de Einstein,
        // en tres puntos», 8 palabras a 11.31 sobre modal 8).
        let ls = [
            linea("La Relatividad Especial y", 11.31, true),
            linea("General de Einstein, en tres", 11.31, true),
            linea("puntos", 11.31, true),
        ];
        assert_eq!(estilo_de(&ls, 8.0), Estilo::Titulo1);
        // Un párrafo largo con rol P al mismo ratio tampoco sube.
        let mut ls: Vec<Linea> = [
            "Texto algo grande de cuerpo con rol de párrafo que sigue",
            "y sigue sin parar, línea tras línea, sin ser un título",
            "porque es texto corrido aunque su tamaño supere al modal",
            "del grupo en el que cayó por el otro cuerpo más pequeño",
            "que domina en caracteres y arrastra el modal hacia abajo",
            "hasta que el cuerpo grande parece un título sin serlo",
        ]
        .iter()
        .map(|t| linea(t, 13.0, false))
        .collect();
        for l in ls.iter_mut() {
            l.fragmentos[0].rol_estructura = Some(RolEstructura::Parrafo);
        }
        assert_eq!(estilo_de(&ls, 10.0), Estilo::Normal);
    }

    #[test]
    fn titulo_por_negrita_a_igual_tamano() {
        // (v0.39) Diapositiva 3 de evolución: título a 28 pt en
        // negrita sobre cuerpo de 28 pt, una línea y corto, es H2.
        let ls = [linea("FACTORES QUE AFECTAN EL PROCESO DE EVOLUCIÓN", 28.0, true)];
        assert_eq!(estilo_de(&ls, 28.0), Estilo::Titulo2);
        // Pero la primera línea en negrita de un párrafo de cuerpo de
        // varias líneas no es un título (diapositiva 2).
        let ls = [
            linea("La evolución biológica es el proceso continuo de transformación", 32.0, true),
            linea("de las especies a través de cambios producidos en sucesivas", 32.0, false),
        ];
        assert_eq!(estilo_de(&ls, 32.0), Estilo::Normal);
        // Ni una línea larga en negrita.
        let ls = [linea("La evolución biológica es el proceso continuo de transformación de las especies a través de cambios", 28.0, true)];
        assert_eq!(estilo_de(&ls, 28.0), Estilo::Normal);
        // Tamaño real del PDF con decimales (27.96) frente al cuerpo
        // modal redondeado (28): también es título.
        let ls = [linea("FACTORES QUE AFECTAN EL PROCESO DE EVOLUCIÓN", 27.96, true)];
        assert_eq!(estilo_de(&ls, 28.0), Estilo::Titulo2);
        // (v0.41) Un título de dos líneas, todo en negrita y corto,
        // también es H2 («¿Hasta cuándo el planeta del astrónomo?»,
        // Cosmos p. 91: con el modal ya bien medido no llega al
        // 1.2× por tamaño y sin esto caía a Normal).
        let ls = [
            linea("¿Hasta cuándo el planeta", 11.31, true),
            linea("del astrónomo?", 11.31, true),
        ];
        assert_eq!(estilo_de(&ls, 10.0), Estilo::Titulo2);
        // Pero tres líneas en negrita (aunque sean 9 palabras) no
        // son un título.
        let ls = [
            linea("Primera en negrita", 11.31, true),
            linea("segunda en negrita", 11.31, true),
            linea("tercera en negrita", 11.31, true),
        ];
        assert_eq!(estilo_de(&ls, 10.0), Estilo::Normal);
    }

    #[test]
    fn rol_h1_sigue_mandando() {
        // Un H1 por rol de estructura es título aunque sea pequeño.
        let mut l = linea("Título pequeño", 11.0, false);
        l.fragmentos[0].rol_estructura = Some(RolEstructura::H1);
        assert_eq!(estilo_de(&[l], 11.0), Estilo::Titulo1);
    }

    #[test]
    fn rol_parrafo_no_sube_a_h1() {
        // (v0.41) Un párrafo de cuerpo con rol P no es título aunque
        // sea grande: a 15 pt sobre cuerpo de 10 pt es Normal, no H1.
        let mut l = linea(
            "Texto grande de cuerpo con rol de párrafo que sigue y sigue sin parar",
            15.0,
            false,
        );
        l.fragmentos[0].rol_estructura = Some(RolEstructura::Parrafo);
        assert_eq!(estilo_de(&[l], 10.0), Estilo::Normal);
        // A 1.3× el cuerpo, el H2 por tamaño se conserva.
        let mut l = linea(
            "Texto algo grande de cuerpo con rol de párrafo que sigue y sigue sin parar",
            13.0,
            false,
        );
        l.fragmentos[0].rol_estructura = Some(RolEstructura::Parrafo);
        assert_eq!(estilo_de(&[l], 10.0), Estilo::Titulo2);
        // La excepción de título por negrita se conserva: una línea
        // en negrita a tamaño de cuerpo con rol P sigue siendo H2
        // (los productores etiquetan títulos de diapositiva como P).
        let mut l = linea("FACTORES QUE AFECTAN EL PROCESO", 28.0, true);
        l.fragmentos[0].rol_estructura = Some(RolEstructura::Parrafo);
        assert_eq!(estilo_de(&[l], 28.0), Estilo::Titulo2);
        // Un fragmento sin rol de bloque (Otro) no rompe el tope:
        // P + Otro sigue siendo cuerpo.
        let mut f1 = fragmento("Texto grande de cuerpo con rol", 15.0, false);
        f1.rol_estructura = Some(RolEstructura::Parrafo);
        let f2 = fragmento("de párrafo que sigue y sigue sin parar", 15.0, false);
        let l = Linea {
            fragmentos: vec![f1, f2],
            x: 53.4,
            y: 100.0,
            tamano: 15.0,
            capitular: None,
        };
        assert_eq!(estilo_de(&[l], 10.0), Estilo::Normal);
        // Pero un párrafo CORTO con rol P no se toca: es un título
        // de diapositiva mal etiquetado («ÓRGANO ANÁLOGO» en
        // evolución, P a 36 pt aunque su gemelo es H1).
        let mut l = linea("ÓRGANO ANÁLOGO", 36.0, false);
        l.fragmentos[0].rol_estructura = Some(RolEstructura::Parrafo);
        assert_eq!(estilo_de(&[l], 24.0), Estilo::Titulo1);
        // Ni un título LARGO todo en negrita con rol P: el título de
        // un artículo (arXiv 2501.05722v1, P a 14 pt en negrita sobre
        // cuerpo de 9 pt) sigue siendo H1; el cuerpo nunca va todo
        // en negrita.
        let mut l1 = linea("An Efficiency Firmware Verification Framework for", 14.0, true);
        l1.fragmentos[0].rol_estructura = Some(RolEstructura::Parrafo);
        let mut l2 = linea("Public Key Infrastructure with Smart Grids", 14.0, true);
        l2.fragmentos[0].rol_estructura = Some(RolEstructura::Parrafo);
        assert_eq!(estilo_de(&[l1, l2], 9.0), Estilo::Titulo1);
    }

    #[test]
    fn tamano_cuerpo_es_la_moda_con_desempate_menor() {
        let ls = vec![
            linea("a", 44.0, false),
            linea("b", 32.0, false),
            linea("c", 32.0, false),
            linea("d", 32.0, false),
        ];
        assert_eq!(tamano_cuerpo_pagina(&ls, true), 32.0);
        // Empate 44/24 (una línea cada uno): gana el menor (el cuerpo).
        let ls = vec![linea("a", 44.0, false), linea("b", 24.0, false)];
        assert_eq!(tamano_cuerpo_pagina(&ls, true), 24.0);
        assert_eq!(tamano_cuerpo_pagina(&[], true), 0.0);
    }

    #[test]
    fn tamano_cuerpo_se_mide_por_caracteres_no_por_lineas() {
        // (v0.40, corrección) Cosmos p. 138: 8 líneas cortas de
        // etiquetas de figura a 6 pt pesaban más que las 7 líneas
        // largas de cuerpo a 10 pt y el cuerpo salía Heading 1
        // (10.3 ≥ 1.4×6). Por caracteres, el cuerpo gana.
        let mut ls = vec![];
        for etiqueta in [
            "PLANETARIAS",
            "GIGANTES",
            "SUPERNOVAS",
            "ENANAS BLANCAS",
            "AGUJEROS NEGROS",
            "baja masa",
            "alta masa",
            "enanas",
        ] {
            ls.push(linea(etiqueta, 6.0, false));
        }
        for renglon in [
            "oxígeno, y éste en magnesio, silicio y toda una serie",
            "desde su nacimiento con elementos más pesados que el",
            "toda una serie de elementos pesados. Cuando las estrellas",
            "más pesados que el hidrógeno y el helio, las estrellas",
            "mueren, expulsan al espacio los elementos que forjaron",
            "en su interior durante millones de años de fusión",
            "y enriquecen el medio interestelar con metales",
        ] {
            ls.push(linea(renglon, 10.0, false));
        }
        assert_eq!(tamano_cuerpo_pagina(&ls, true), 10.0);
        // Cosmos p. 199 (cuadro del panel): dos líneas de anotación
        // a 5.1 pt empataban con las dos del pie a 7.2 pt y el
        // desempate al menor dejaba el modal en 5 pt, con lo que el
        // pie salía Heading 1 (7.2 ≥ 1.4×5). Por caracteres, el pie
        // gana y queda Normal. Es el modal INTERNO del cuadro: el
        // pie es el cuerpo del cuadro y no se excluye (false).
        let ls = vec![
            linea("Este mapa muestra las variaciones de", 5.1, false),
            linea("temperatura en el fondo cósmico de", 5.1, false),
            linea("Figura 46.3. Historia. Breve esquema de la", 7.2, false),
            linea("evolución del Universo, desde el Big Bang", 7.2, false),
        ];
        assert_eq!(tamano_cuerpo_pagina(&ls, false), 7.0);
    }

    #[test]
    fn pie_largo_no_se_lleva_el_modal_de_la_pagina() {
        // (v0.41) Cosmos pp. 90–91: un pie largo a 7.2 pt con más
        // caracteres que el cuerpo a 10.29 pt se llevaba el modal y
        // el cuerpo salía Heading 1. En la página, el pie no es
        // cuerpo: se excluyen su primera línea y sus continuaciones.
        let ls = vec![
            linea_en(
                "Figura 19.2. De lejos. Dado su tamaño y su lejanía,",
                7.2,
                false,
                100.0,
            ),
            linea_en(
                "sólo el telescopio espacial Hubble y los telescopios",
                7.2,
                false,
                110.3,
            ),
            linea_en(
                "terrestres equipados con instrumentos de óptica",
                7.2,
                false,
                120.6,
            ),
            linea_en(
                "o pasan directamente de sólido a gas. La atmósfera",
                10.29,
                false,
                200.0,
            ),
            linea_en(
                "sólo existe cuando Plutón se encuentra en su perihelio,",
                10.29,
                false,
                212.9,
            ),
        ];
        assert_eq!(tamano_cuerpo_pagina(&ls, true), 10.0);
        // En un cuadro, el pie es el cuerpo del cuadro y sí cuenta.
        assert_eq!(tamano_cuerpo_pagina(&ls, false), 7.0);
    }

    #[test]
    fn pie_solo_no_vacia_el_modal() {
        // Un cuadro con solo su pie: al excluir no queda ningún
        // carácter y se mide con todas las líneas, como antes.
        let ls = vec![
            linea_en(
                "Figura 1.1. Nuestro pequeño Sistema Solar,",
                7.2,
                false,
                100.0,
            ),
            linea_en(
                "que se encuentra en uno de los brazos espirales.",
                7.2,
                false,
                110.3,
            ),
        ];
        assert_eq!(tamano_cuerpo_pagina(&ls, true), 7.0);
    }

    #[test]
    fn pie_mayor_que_el_resto_no_se_excluye() {
        // (v0.41) Un pie que es lo más grande de su lote (una región
        // de figura con solo su pie y unas etiquetas pequeñas) no se
        // excluye: excluirlo dejaría el modal en las etiquetas y el
        // propio pie subiría a título (arXiv 2404.15506v4, Figura 6
        // a 9.97 pt sobre etiquetas a 7 pt: salía Heading 1).
        let ls = vec![
            linea_en(
                "Figure 6: Dense-SLAM Mapping. Existing SOTA methods",
                9.97,
                true,
                100.0,
            ),
            linea_en("etiqueta", 7.0, false, 120.0),
            linea_en("otra", 7.0, false, 130.0),
        ];
        assert_eq!(tamano_cuerpo_pagina(&ls, true), 10.0);
    }

    #[test]
    fn sin_cuerpo_medido_umbrales_absolutos() {
        // Sin cuerpo medido se conservan los umbrales de antes.
        assert_eq!(nivel_titulo_por_tamano(16.0, 0.0), Some(Estilo::Titulo1));
        assert_eq!(nivel_titulo_por_tamano(13.0, 0.0), Some(Estilo::Titulo2));
        assert_eq!(nivel_titulo_por_tamano(12.0, 0.0), None);
    }
}
#[cfg(test)]
mod pruebas_pie_columna {
    use super::*;
    use crate::lineas::Corrida;
    use crate::modelo::Alineacion;
    use crate::pdf_entrada::FormaNativa;

    fn corrida(texto: &str, tamano: f32) -> Corrida {
        Corrida {
            texto: texto.to_string(),
            negrita: false,
            cursiva: false,
            subrayado: false,
            tachado: false,
            vert_align: crate::lineas::VertAlign::Ninguno,
            resaltado: None,
            tamano,
            fuente: "Frutiger".to_string(),
            color: None,
            enlace: None,
            enlace_interno: None,
            nota_pie: None,
            campo_formulario: None,
            lang: None,
            espaciado_letra_pt: 0.0,
        }
    }

    fn leyenda() -> Bloque {
        Bloque::Parrafo {
            corridas: vec![corrida("Figura 1.1. Nuestro pequeño Sistema Solar,", 7.2)],
            estilo: Estilo::Normal,
            lista: None,
            espacio_antes_pt: 0.0,
            espacio_despues_pt: -1.0,
            centrado: false,
            justificado: false,
            colgante_pt: 0.0,
            // Simula una leyenda que en la reconstrucción salió con
            // alineación derecha medida (borde sobre la imagen).
            sangria_derecha_pt: Some(300.0),
            alineacion_derecha: true,
            sombreado: Some("1948A0".to_string()),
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
    fn leyenda_en_columna_no_se_alinea_a_la_derecha() {
        // (v0.39) Geometría real de la Figura 1.1 del Cosmos (PDF p15):
        // columna azul x 0..205.9, foto 178.9×133.6, leyenda a la
        // izquierda en x 44.4. La sangría de la columna es un
        // estrechamiento, no una alineación: la leyenda debe quedar
        // a la izquierda con w:ind w:right, sin jc=right.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            (
                Bloque::Forma {
                    forma: FormaNativa::Rectangulo,
                    x_pt: 0.0,
                    y_pt: 73.6,
                    ancho_pt: 205.9,
                    alto_pt: 475.2,
                    grosor_pt: 0.0,
                    color_trazo: (0, 0, 0),
                    color_relleno: Some((0x19, 0x48, 0xA0)),
                    con_trazo: false,
                    anclado: false,
                    detras: false,
                    ancla_parrafo: false,
                    rect_original: None,
                    polilineas: vec![],
                    espacio_antes_pt: 0.0,
                    texto_dentro: Vec::new(),
                    de_racimo: false,
                punteado: None,
                },
                73.6,
            ),
            (
                Bloque::Imagen {
                    medio: 0,
                    ancho_pt: 178.9,
                    alto_pt: 133.6,
                    descripcion: None,
                    alineacion: Alineacion::Izquierda,
                    espacio_antes_pt: 0.0,
                    sombreado: None,
                    sangria_izquierda_pt: None,
                    sangria_derecha_pt: None,
                    keep_next: false,
                },
                85.2,
            ),
            (leyenda(), 230.0),
        ];
        let n = recoger_figuras_en_columna(&mut bloques, 612.0, 792.0, (53.0, 51.0, 53.0, 53.0));
        assert_eq!(n, 1);
        let mut vista = None;
        for (b, _) in &bloques {
            if let Bloque::Parrafo {
                sangria_derecha_pt,
                alineacion_derecha,
                ..
            } = b
            {
                vista = Some((*sangria_derecha_pt, *alineacion_derecha));
            }
        }
        let (der, alineada) = vista.expect("la leyenda sigue en los bloques");
        // der = borde derecho del texto (561) - borde del recto
        // (205.9) = 355.1 pt: la leyenda queda a la izquierda con
        // 152.9 pt de ancho (el de la columna); la alineación medida
        // se borra.
        assert!((der.unwrap() - 355.1).abs() < 0.5, "der={:?}", der);
        assert!(!alineada, "la leyenda no va alineada a la derecha");
    }

    #[test]
    fn columna_recortada_por_cropbox_recoge_su_figura_de_arriba() {
        // (v0.41, punto 2) Misma geometría que el test anterior, pero
        // como la emite v0.40 con CropBox: la columna pintada en
        // y 73.6..548.8 sale recortada a y 180..548.8 (205.9×368.8) y
        // su figura queda en y 85.2, por encima del borde visible.
        // Con la ventana recortada la figura quedaba fuera y la
        // columna no se suprimía (Cosmos: 40 columnas en v0.39, 60
        // en v0.40); con el rectángulo pintado se recoge el par y la
        // columna se suprime.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            (
                Bloque::Forma {
                    forma: FormaNativa::Rectangulo,
                    x_pt: 0.0,
                    y_pt: 180.0,
                    ancho_pt: 205.9,
                    alto_pt: 368.8,
                    grosor_pt: 0.0,
                    color_trazo: (0, 0, 0),
                    color_relleno: Some((0x19, 0x48, 0xA0)),
                    con_trazo: false,
                    anclado: false,
                    detras: false,
                    ancla_parrafo: false,
                    rect_original: Some((0.0, 73.6, 205.9, 548.8)),
                    polilineas: vec![],
                    espacio_antes_pt: 0.0,
                    texto_dentro: Vec::new(),
                    de_racimo: false,
                punteado: None,
                },
                180.0,
            ),
            (
                Bloque::Imagen {
                    medio: 0,
                    ancho_pt: 178.9,
                    alto_pt: 133.6,
                    descripcion: None,
                    alineacion: Alineacion::Izquierda,
                    espacio_antes_pt: 0.0,
                    sombreado: None,
                    sangria_izquierda_pt: None,
                    sangria_derecha_pt: None,
                    keep_next: false,
                },
                85.2,
            ),
            (leyenda(), 230.0),
        ];
        let n = recoger_figuras_en_columna(&mut bloques, 612.0, 792.0, (53.0, 51.0, 53.0, 53.0));
        assert_eq!(n, 1, "la figura de arriba de la columna recortada se recoge");
        // (v0.43, punto 2) El rectángulo YA NO se suprime: queda como
        // forma anclada detrás y es él quien da el fondo azul (antes
        // se quitaba y su color vivía como sombreado de los párrafos,
        // que tapaba el cuerpo reabierto). La columna se conserva.
        assert!(
            bloques.iter().any(|(b, _)| matches!(
                b,
                Bloque::Forma {
                    color_relleno: Some((0x19, 0x48, 0xA0)),
                    anclado: true,
                    detras: true,
                    ..
                }
            )),
            "la columna recortada queda como forma anclada detrás"
        );
    }
}
#[cfg(test)]
mod pruebas_anclas {
    use super::*;
    use crate::documento_logico::Celda;
    use crate::lineas::Corrida;
    use crate::modelo::Alineacion;
    use crate::pdf_entrada::{FormatoImagen, FormaNativa, Fragmento, ImagenExtraida, PaginaExtraida};

    fn corrida(texto: &str, tamano: f32) -> Corrida {
        Corrida {
            texto: texto.to_string(),
            negrita: false,
            cursiva: false,
            subrayado: false,
            tachado: false,
            vert_align: VertAlign::Ninguno,
            resaltado: None,
            tamano,
            fuente: String::new(),
            color: None,
            enlace: None,
            enlace_interno: None,
            nota_pie: None,
            campo_formulario: None,
            lang: None,
            espaciado_letra_pt: 0.0,
        }
    }

    fn fragmento(x: f32, y: f32, tamano: f32, ancho: f32) -> Fragmento {
        Fragmento {
            texto: "x".to_string(),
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

    fn imagen_extraida(x: f32, y: f32, ancho: f32, alto: f32) -> ImagenExtraida {
        ImagenExtraida {
            x,
            y,
            ancho_pt: ancho,
            alto_pt: alto,
            datos: vec![],
            formato: FormatoImagen::Jpeg,
            nombre: "Im0".to_string(),
            id_objeto: (1, 0),
            orden: 0,
            mcid: None,
            descripcion: None,
            ejes_alineados: true,
            espejo_x: false,
            espejo_y: false,
            rect_original: None,
        }
    }

    fn pagina(fragmentos: Vec<Fragmento>, imagenes: Vec<ImagenExtraida>) -> PaginaExtraida {
        PaginaExtraida {
            numero: 74,
            ancho_pt: 612.0,
            alto_pt: 792.0,
            cropbox: None,
            cropbox_descartado: None,
            cropbox_descartado_por_figura: false,
            rotacion: 0,
            fragmentos,
            tiene_imagen: !imagenes.is_empty(),
            imagenes,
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

    /// Márgenes del Cosmos (arriba, derecha, abajo, izquierda).
    fn margenes() -> (f32, f32, f32, f32) {
        (33.5, 51.0, 33.5, 53.0)
    }

    fn banda() -> (Bloque, f32) {
        (
            Bloque::Forma {
                forma: crate::pdf_entrada::FormaNativa::Rectangulo,
                x_pt: 0.0,
                y_pt: -5.2,
                ancho_pt: 612.1,
                alto_pt: 181.2,
                grosor_pt: 0.0,
                color_trazo: (0, 0, 0),
                color_relleno: Some((25, 72, 160)),
                con_trazo: false,
                anclado: true,
                detras: true,
                ancla_parrafo: false,
                rect_original: None,
                polilineas: vec![],
                espacio_antes_pt: 0.0,
                texto_dentro: Vec::new(),
                de_racimo: false,
            punteado: None,
            },
            -5.2,
        )
    }

    fn imagen_en_linea(y: f32, ancho: f32, alto: f32) -> (Bloque, f32) {
        (
            Bloque::Imagen {
                medio: 0,
                ancho_pt: ancho,
                alto_pt: alto,
                descripcion: None,
                alineacion: Alineacion::Derecha,
                espacio_antes_pt: 0.0,
                sombreado: None,
                sangria_izquierda_pt: None,
                sangria_derecha_pt: None,
                keep_next: false,
            },
            y,
        )
    }

    fn imagen_anclada(x: f32, y: f32, ancho: f32, alto: f32) -> (Bloque, f32) {
        (
            Bloque::ImagenAnclada {
                medio: 0,
                x_pt: x,
                y_pt: y,
                ancho_pt: ancho,
                alto_pt: alto,
                descripcion: None,
                detras: false,
                ancla_parrafo: false,
                keep_next: false,
            },
            y,
        )
    }

    fn parrafo(texto: &str, y: f32, fin_y: f32, tam: f32, paso: f32) -> (Bloque, f32) {
        (
            Bloque::Parrafo {
                corridas: vec![corrida(texto, tam)],
                estilo: Estilo::Normal,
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
                fin: (fin_y, tam),
                paso_linea_pt: paso,
                borde_inferior: None,
                linea_exacta_panel: false,
            },
            y,
        )
    }

    #[test]
    fn fila_que_cabe_sigue_en_linea() {
        // Dos fotos de 200 pt con hueco de 10: 410 pt ≤ 508.
        let lista = vec![
            imagen_extraida(53.0, 100.0, 200.0, 150.0),
            imagen_extraida(263.0, 100.0, 200.0, 150.0),
        ];
        let refs: Vec<&ImagenExtraida> = lista.iter().collect();
        let fila = vec![
            (0, 200.0, 150.0, None),
            (1, 200.0, 150.0, None),
        ];
        let bloques = bloques_para_banda(&refs, fila, Alineacion::Izquierda, 508.0, 53.0);
        assert_eq!(bloques.len(), 1);
        assert!(
            matches!(bloques[0].0, Bloque::FilaImagenes { .. }),
            "la fila que cabe sigue siendo FilaImagenes: {:?}",
            bloques[0].0
        );
    }

    #[test]
    fn fila_que_no_cabe_sale_anclada() {
        // Cosmos p85: 382.6 + 14.9 de hueco + 162 = 559.5 pt > 508.
        let lista = vec![
            imagen_extraida(0.0, 73.7, 382.6, 391.4),
            imagen_extraida(397.5, 194.8, 162.0, 226.4),
        ];
        let refs: Vec<&ImagenExtraida> = lista.iter().collect();
        let fila = vec![
            (0, 382.6, 391.4, None),
            (1, 162.0, 226.4, None),
        ];
        let bloques = bloques_para_banda(&refs, fila, Alineacion::Izquierda, 508.0, 53.0);
        assert_eq!(bloques.len(), 2, "la fila que no cabe se parte en dos figuras");
        for (i, (x, y, ancho, alto)) in
            [(0.0, 73.7, 382.6, 391.4), (397.5, 194.8, 162.0, 226.4)]
                .iter()
                .enumerate()
        {
            match &bloques[i].0 {
                Bloque::ImagenAnclada {
                    x_pt,
                    y_pt,
                    ancho_pt,
                    alto_pt,
                    ancla_parrafo,
                    ..
                } => {
                    assert!((x_pt - x).abs() < 0.1, "x_pt={}", x_pt);
                    assert!((y_pt - y).abs() < 0.1, "y_pt={}", y_pt);
                    assert!((ancho_pt - ancho).abs() < 0.1);
                    assert!((alto_pt - alto).abs() < 0.1);
                    assert!((bloques[i].1 - y).abs() < 0.1, "la y del bloque es la de la foto");
                    // (v0.43, Trabajador B) La fila que no cabe se
                    // ancla a su párrafo portador, no a la página.
                    assert!(*ancla_parrafo, "la foto anclada va a párrafo");
                }
                otro => panic!("se esperaba ImagenAnclada en [{}], hay {:?}", i, otro),
            }
        }
    }

    #[test]
    fn fila_desplazada_de_su_alineacion_sale_anclada() {
        // (v0.43, Trabajador B) Fig 47.2 del Cosmos: dos fotos lado
        // a lado en la columna central (x 219..548, ancho útil
        // 53..561): caben en el ancho útil, pero su x no encaja en
        // la alineación izquierda (empiezan 166 pt dentro del
        // margen). En línea saldrían pegadas al margen y se
        // montarían sobre la figura de la columna vecina; ancladas
        // a su párrafo reproducen su x medida.
        let lista = vec![
            imagen_extraida(219.2, 73.0, 164.4, 93.3),
            imagen_extraida(383.6, 73.0, 164.4, 93.3),
        ];
        let refs: Vec<&ImagenExtraida> = lista.iter().collect();
        let fila = vec![(0, 164.4, 93.3, None), (1, 164.4, 93.3, None)];
        let bloques = bloques_para_banda(&refs, fila, Alineacion::Izquierda, 508.0, 53.0);
        assert_eq!(bloques.len(), 2, "la fila desplazada se parte en dos figuras");
        for (i, (x, y)) in [(219.2, 73.0), (383.6, 73.0)].iter().enumerate() {
            match &bloques[i].0 {
                Bloque::ImagenAnclada {
                    x_pt,
                    y_pt,
                    ancla_parrafo,
                    ..
                } => {
                    assert!((*x_pt - x).abs() < 0.1, "x_pt={}", x_pt);
                    assert!((*y_pt - y).abs() < 0.1, "y_pt={}", y_pt);
                    assert!(*ancla_parrafo, "la foto desplazada va a párrafo");
                }
                otro => panic!("se esperaba ImagenAnclada en [{}], hay {:?}", i, otro),
            }
        }
    }

    #[test]
    fn una_foto_sola_sigue_en_linea() {
        let lista = vec![imagen_extraida(229.2, 73.6, 382.8, 440.9)];
        let refs: Vec<&ImagenExtraida> = lista.iter().collect();
        let fila = vec![(0, 382.8, 440.9, None)];
        let bloques = bloques_para_banda(&refs, fila, Alineacion::Derecha, 508.0, 53.0);
        assert_eq!(bloques.len(), 1);
        assert!(matches!(bloques[0].0, Bloque::Imagen { .. }));
    }

    #[test]
    fn anclada_une_su_pie_adelante() {
        // Cosmos p85: dos anclas seguidas y los dos pies después;
        // cada ancla reclama su propio pie (el más cercano por
        // debajo de su borde inferior).
        let mut bloques = vec![
            imagen_anclada(0.0, 73.7, 382.6, 391.4),
            imagen_anclada(397.5, 194.8, 162.0, 226.4),
            parrafo("Figura 18.2. Detalle.", 435.0, 475.0, 7.5, 10.3),
            parrafo("Figura 18.1. Nubes gigantes.", 479.0, 506.0, 7.5, 10.3),
        ];
        assert_eq!(unir_figura_con_pie(&mut bloques), 2);
        assert!(matches!(
            &bloques[0].0,
            Bloque::ImagenAnclada { keep_next: true, .. }
        ));
        assert!(matches!(
            &bloques[1].0,
            Bloque::ImagenAnclada { keep_next: true, .. }
        ));
    }

    #[test]
    fn anclada_no_une_pie_lejano() {
        let mut bloques = vec![
            imagen_anclada(0.0, 100.0, 200.0, 100.0),
            parrafo("Figura 1.1. Lejana.", 300.0, 310.0, 7.5, 10.3),
        ];
        assert_eq!(unir_figura_con_pie(&mut bloques), 0);
        assert!(matches!(
            &bloques[0].0,
            Bloque::ImagenAnclada {
                keep_next: false,
                ..
            }
        ));
    }

    #[test]
    fn lado_a_lado_ancla_y_estrecha() {
        // Cosmos p74 (geometría reducida a 5 renglones): banda,
        // foto de Titán a la derecha y texto en columna angosta a
        // la izquierda, con su pie bajo la foto.
        let mut frags = vec![];
        for (i, y) in [202.0, 215.0, 228.0, 241.0, 254.0].iter().enumerate() {
            let _ = i;
            frags.push(fragmento(53.4, *y, 10.3, 157.3));
        }
        frags.push(fragmento(230.0, 530.0, 7.5, 263.6));
        let pag = pagina(
            frags,
            vec![imagen_extraida(229.2, 73.6, 382.8, 440.9)],
        );
        let mut bloques = vec![
            banda(),
            imagen_en_linea(73.6, 382.8, 440.9),
            parrafo("composición. En esta labor participaron dos instrumentos de Cassini, INMS y CAPS, capaces de medir in situ la composición y la densidad de la estratosfera de Titán y las partículas de su ionosfera, respectivamente.", 202.0, 254.0, 10.3, 12.9),
            parrafo("Figura 15.3. Neblina.", 530.0, 530.0, 7.5, 10.3),
        ];
        let (n, pies) = anclar_lado_a_lado(&mut bloques, &pag, margenes(), 1.25, 6.0, &Config::default());
        assert_eq!(n, 1, "una figura anclada");
        assert_eq!(pies, 1, "R52: reserva grande sin flujo debajo: pie anclado");
        // La foto queda anclada en su posición medida.
        assert!(
            matches!(&bloques[1].0, Bloque::ImagenAnclada { x_pt, y_pt, .. } if (*x_pt - 229.2).abs() < 0.1 && (*y_pt - 73.6).abs() < 0.1),
            "la foto debe anclarse en (229.2, 73.6): {:?}",
            bloques[1].0
        );
        // El cuerpo lleva la sangría derecha medida (561 - 210.7).
        let cuerpo = bloques
            .iter()
            .find(|(b, _)| matches!(b, Bloque::Parrafo { .. }))
            .unwrap();
        if let Bloque::Parrafo {
            sangria_derecha_pt, ..
        } = &cuerpo.0
        {
            let der = sangria_derecha_pt.expect("el cuerpo lateral lleva sangría derecha");
            assert!((der - 350.3).abs() < 0.5, "sangría derecha: {:.1}, se esperaban 350.3", der);
        }
        // Espaciador antes del cuerpo (primer bloque real): su
        // baseline debe caer en 202 (202 - 9.3 - 33.5 - 2 - 16.5,
        // con el desplazamiento de página normal, no el 29 de
        // capítulo).
        let esp = bloques
            .iter()
            .find_map(|(b, _)| match b {
                Bloque::Espaciador { alto_pt } => Some(*alto_pt),
                _ => None,
            })
            .expect("falta el espaciador antes del cuerpo");
        assert!((esp - 140.7).abs() < 1.0, "espaciador: {:.1}, se esperaban ~140.7", esp);
        // (v0.69, R52) El pie no se solapa con el cuerpo (termina
        // en 254) y debajo no sigue flujo en su columna: en vez de
        // reservar en flujo la altura de la foto (440,9 pt) con un
        // espacio-antes enorme, se ancla como cuadro en su columna
        // medida bajo su foto (x 230, ancho 263,6).
        let pie = bloques
            .iter()
            .find(|(b, _)| matches!(b, Bloque::CuadroTexto { parrafos, .. } if parrafos.iter().any(|p| p.corridas.iter().any(|c| c.texto.starts_with("Figura 15.3")))))
            .unwrap();
        if let Bloque::CuadroTexto { x_pt, ancho_pt, .. } = &pie.0 {
            assert!((*x_pt - 230.0).abs() < 0.5, "x pie: {:.1}", x_pt);
            assert!((*ancho_pt - 263.6).abs() < 0.5, "ancho pie: {:.1}", ancho_pt);
        }
    }

    #[test]
    fn dos_fotos_que_no_caben_son_anclas_con_pie() {
        // Cosmos p85: la fila no cabe, así que las dos fotos ya
        // vienen ancladas (lo que hace bloques_para_banda); el pase
        // les une el pie, estrecha el pie de la derecha a su columna
        // y coloca los pies en su y medida.
        let mut frags = vec![];
        for y in [435.0, 445.0, 455.0, 465.0, 475.0] {
            frags.push(fragmento(398.1, y, 7.5, 144.3));
        }
        for y in [479.0, 489.0, 499.0, 509.0] {
            frags.push(fragmento(44.4, y, 7.5, 326.4));
        }
        let pag = pagina(
            frags,
            vec![
                imagen_extraida(0.0, 73.7, 382.6, 391.4),
                imagen_extraida(397.5, 194.8, 162.0, 226.4),
            ],
        );
        let mut bloques = vec![
            banda(),
            imagen_anclada(0.0, 73.7, 382.6, 391.4),
            imagen_anclada(397.5, 194.8, 162.0, 226.4),
            parrafo("Figura 18.2. Detalle.", 435.0, 475.0, 7.5, 10.3),
            parrafo("Figura 18.1. Nubes gigantes.", 479.0, 509.0, 7.5, 10.3),
        ];
        let (n, pies) = anclar_lado_a_lado(&mut bloques, &pag, margenes(), 1.25, 6.0, &Config::default());
        assert_eq!(n, 2, "dos figuras ancladas");
        assert_eq!(pies, 2, "R52: reserva grande sin flujo debajo: pies anclados");
        // Las dos llevan keepNext con su pie.
        assert!(matches!(
            &bloques[1].0,
            Bloque::ImagenAnclada { keep_next: true, .. }
        ));
        assert!(matches!(
            &bloques[2].0,
            Bloque::ImagenAnclada { keep_next: true, .. }
        ));
        // (v0.69, R52) Ambos pies se anclan como cuadro en su
        // columna medida (18.2: x 398.1-542.4; 18.1: x 44.4-370.8)
        // en vez de reservar en flujo la altura de sus fotos con
        // espaciador/espacio-antes enormes.
        for (nombre, x_esperada) in [("Figura 18.2", 398.1), ("Figura 18.1", 44.4)] {
            let pie = bloques
                .iter()
                .find(|(b, _)| matches!(b, Bloque::CuadroTexto { parrafos, .. } if parrafos.iter().any(|p| p.corridas.iter().any(|c| c.texto.starts_with(nombre)))))
                .unwrap_or_else(|| panic!("falta el cuadro del pie {}", nombre));
            if let Bloque::CuadroTexto { x_pt, .. } = &pie.0 {
                assert!((*x_pt - x_esperada).abs() < 0.5, "x {}: {:.1}", nombre, x_pt);
            }
        }
    }

    #[test]
    fn fila_que_cabe_no_se_toca() {
        // Foto + texto que sí caben en una fila: la fila sigue en
        // línea y el pase no ancla nada.
        let pag = pagina(
            vec![fragmento(53.0, 300.0, 10.0, 400.0)],
            vec![
                imagen_extraida(53.0, 100.0, 200.0, 150.0),
                imagen_extraida(263.0, 100.0, 200.0, 150.0),
            ],
        );
        let mut bloques = vec![
            banda(),
            (
                Bloque::FilaImagenes {
                    imagenes: vec![
                        crate::documento_logico::ElementoFila::Imagen {
                            medio: 0,
                            ancho_pt: 200.0,
                            alto_pt: 150.0,
                            descripcion: None,
                            hueco_antes_pt: 0.0,
                        },
                        crate::documento_logico::ElementoFila::Imagen {
                            medio: 1,
                            ancho_pt: 200.0,
                            alto_pt: 150.0,
                            descripcion: None,
                            hueco_antes_pt: 10.0,
                        },
                    ],
                    alineacion: Alineacion::Izquierda,
                    espacio_antes_pt: 0.0,
                },
                100.0,
            ),
            parrafo("Cuerpo bajo las fotos.", 300.0, 310.0, 10.0, 12.5),
        ];
        let (n, pies) = anclar_lado_a_lado(&mut bloques, &pag, margenes(), 1.25, 6.0, &Config::default());
        assert_eq!(n, 0);
        assert_eq!(pies, 0);
        assert!(matches!(bloques[1].0, Bloque::FilaImagenes { .. }));
    }

    #[test]
    fn no_actua_en_pagina_a_dos_columnas() {
        // Con una sección a 2 columnas, las sangrías medidas sobre
        // el ancho útil estrecharían el párrafo hasta desaparecer:
        // el pase no toca la página.
        let pag = pagina(
            vec![fragmento(53.4, 202.0, 10.3, 157.3)],
            vec![imagen_extraida(229.2, 73.6, 382.8, 440.9)],
        );
        let mut bloques = vec![
            banda(),
            (
                Bloque::CambioColumnas {
                    num: 2,
                    espacio_pt: 18.0,
                    ancho_pt: 612.0,
                    alto_pt: 792.0,
                    minimo: false,
                },
                100.0,
            ),
            imagen_en_linea(73.6, 382.8, 440.9),
            parrafo("Texto lateral.", 202.0, 212.0, 10.3, 12.9),
        ];
        let (n, pies) = anclar_lado_a_lado(&mut bloques, &pag, margenes(), 1.25, 6.0, &Config::default());
        assert_eq!(n, 0);
        assert_eq!(pies, 0);
        assert!(matches!(bloques[2].0, Bloque::Imagen { .. }));
    }

    #[test]
    fn pie_solapado_se_ancla_como_cuadro() {
        // Cosmos p74 (geometría real): el pie 15.3 se intercala
        // con las dos últimas líneas del cuerpo (pie 528.6/538.9
        // entre cuerpo 537.9/550.7): en flujo caería ~68 pt bajo su
        // foto. Se ancla como cuadro de texto en su posición medida,
        // con sus dos líneas reunidas; los fragmentos de cuerpo
        // entre medias se quedan en flujo.
        let mut frags = vec![];
        for i in 0..26 {
            frags.push(fragmento(53.4, 202.0 + i as f32 * 12.9, 10.3, 157.3));
        }
        frags.push(fragmento(53.4, 537.9, 10.3, 119.6));
        frags.push(fragmento(53.4, 550.7, 10.3, 103.6));
        frags.push(fragmento(230.0, 528.6, 7.5, 263.6));
        frags.push(fragmento(230.0, 538.9, 7.5, 237.2));
        let pag = pagina(
            frags,
            vec![imagen_extraida(229.2, 73.6, 382.8, 440.9)],
        );
        let mut bloques = vec![
            banda(),
            imagen_en_linea(73.6, 382.8, 440.9),
            parrafo("composición. En esta labor participaron dos instrumentos de Cassini, INMS y CAPS, capaces de medir in situ la composición y la densidad de la estratosfera de Titán y las partículas de su ionosfera, respectivamente. Además de estas medidas pioneras, la gran proximidad de Cassini a Titán permitió tomar imágenes del satélite que llegan a mostrar detalles menores de 100 metros en algunas regiones del disco, y también fotografió con gran resolución la zona elegida para el aterrizaje de la sonda Huygens, que tuvo lugar el 14 de enero de 2005. Ni siquiera la opacidad de las nieblas de la atmósfera de Titán constituye un obstáculo para Cassini, ya que los instrumentos VIMS y CIRS son capaces de “ver” a través de las nubes y nos mostrarán detalles de la superficie de Titán hasta ahora escondidos. El radar a bordo de la nave nos revelará, finalmente,", 202.0, 524.5, 10.3, 12.9),
            parrafo("Figura 15.3. Neblina. Sobre la atmósfera de Titán se forma una espesa neblina", 528.6, 528.6, 7.5, 10.3),
            parrafo("la naturaleza sólida o líquida", 537.9, 537.9, 10.3, 12.9),
            parrafo("debido a la ruptura de las moléculas de metano por la radiación solar.", 538.9, 538.9, 7.5, 10.3),
            parrafo("de la superficie de Titán.", 550.7, 550.7, 10.3, 12.9),
        ];
        let (n, pies) = anclar_lado_a_lado(&mut bloques, &pag, margenes(), 1.25, 6.0, &Config::default());
        assert_eq!(n, 1, "una figura anclada");
        assert_eq!(pies, 1, "el pie solapado se ancla");
        // El pie es ahora un cuadro de texto en su posición medida:
        // x 230, y 528.6-6.75=521.85, ancho 263.6.
        let cuadro = bloques
            .iter()
            .find(|(b, _)| matches!(b, Bloque::CuadroTexto { .. }))
            .expect("falta el cuadro de texto del pie");
        if let Bloque::CuadroTexto {
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
            parrafos,
            ..
        } = &cuadro.0
        {
            assert!((x_pt - 230.0).abs() < 0.5, "x cuadro: {:.1}", x_pt);
            assert!((y_pt - 521.9).abs() < 0.5, "y cuadro: {:.1}", y_pt);
            assert!((ancho_pt - 263.6).abs() < 0.5, "ancho cuadro: {:.1}", ancho_pt);
            assert!(
                *alto_pt > 20.0 && *alto_pt < 35.0,
                "alto cuadro: {:.1}",
                alto_pt
            );
            let texto: String = parrafos[0]
                .corridas
                .iter()
                .map(|c| c.texto.as_str())
                .collect();
            assert!(
                texto.starts_with("Figura 15.3. Neblina."),
                "texto cuadro: {:?}",
                texto
            );
            assert!(
                texto.contains("debido a la ruptura"),
                "el cuadro reúne la continuación: {:?}",
                texto
            );
        }
        // La continuación ya no está como bloque propio; los
        // fragmentos de cuerpo siguen en flujo.
        assert!(
            !bloques.iter().any(|(b, _)| matches!(b, Bloque::Parrafo { corridas, .. } if corridas.iter().any(|c| c.texto.starts_with("debido")))),
            "la continuación se reunió en el cuadro"
        );
        assert!(
            bloques.iter().any(|(b, _)| matches!(b, Bloque::Parrafo { corridas, .. } if corridas.iter().any(|c| c.texto.starts_with("la naturaleza")))),
            "el fragmento de cuerpo sigue en flujo"
        );
        assert!(
            bloques.iter().any(|(b, _)| matches!(b, Bloque::Parrafo { corridas, .. } if corridas.iter().any(|c| c.texto.starts_with("de la superficie")))),
            "el último fragmento de cuerpo sigue en flujo"
        );
    }

    #[test]
    fn pie_solapado_en_tabla_se_ancla() {
        // Cosmos p74 (caso real): las líneas intercaladas
        // cuerpo/pie se reconstruyen como tabla real de 2 columnas
        // (cuerpo en la izquierda, pie en la derecha). La celda del
        // pie es la continuación: se extrae al cuadro y se vacía;
        // las celdas de cuerpo quedan en la tabla.
        let mut frags = vec![];
        for i in 0..26 {
            frags.push(fragmento(53.4, 202.0 + i as f32 * 12.9, 10.3, 157.3));
        }
        frags.push(fragmento(53.4, 537.9, 10.3, 119.6));
        frags.push(fragmento(53.4, 550.7, 10.3, 103.6));
        frags.push(fragmento(230.0, 528.6, 7.5, 263.6));
        frags.push(fragmento(230.0, 538.9, 7.5, 237.2));
        let pag = pagina(
            frags,
            vec![imagen_extraida(229.2, 73.6, 382.8, 440.9)],
        );
        let celda = |texto: &str, tam: f32, x0: f32, x1: f32, y: f32| {
            let mut c = Celda::vacia();
            c.lineas = vec![vec![corrida(texto, tam)]];
            c.lineas_x = vec![(x0, x1)];
            c.lineas_y = vec![y];
            c.fin_x = x1;
            c
        };
        let mut bloques = vec![
            banda(),
            imagen_en_linea(73.6, 382.8, 440.9),
            parrafo("composición. En esta labor participaron dos instrumentos de Cassini, INMS y CAPS, capaces de medir in situ la composición y la densidad de la estratosfera de Titán y las partículas de su ionosfera, respectivamente. Además de estas medidas pioneras, la gran proximidad de Cassini a Titán permitió tomar imágenes del satélite que llegan a mostrar detalles menores de 100 metros en algunas regiones del disco, y también fotografió con gran resolución la zona elegida para el aterrizaje de la sonda Huygens, que tuvo lugar el 14 de enero de 2005. Ni siquiera la opacidad de las nieblas de la atmósfera de Titán constituye un obstáculo para Cassini, ya que los instrumentos VIMS y CIRS son capaces de “ver” a través de las nubes y nos mostrarán detalles de la superficie de Titán hasta ahora escondidos. El radar a bordo de la nave nos revelará, finalmente,", 202.0, 524.5, 10.3, 12.9),
            parrafo("Figura 15.3. Neblina. Sobre la atmósfera de Titán se forma una espesa neblina", 528.6, 528.6, 7.5, 10.3),
            (
                Bloque::Tabla {
                    anchos_pt: vec![162.3, 260.8],
                    encabezado: None,
                    filas: vec![
                        vec![
                            celda("la naturaleza sólida o líquida", 10.3, 53.4, 173.0, 537.9),
                            celda("debido a la ruptura de las moléculas de metano por la radiación solar.", 7.5, 230.0, 467.2, 538.9),
                        ],
                        vec![
                            celda("de la superficie de Titán.", 10.3, 53.4, 157.0, 550.7),
                            Celda::vacia(),
                        ],
                    ],
                    con_bordes: false,
                    bordes_medidos: None,
                    titulo: None,
                    medidas_fila: vec![],
                    relleno_vertical_pt: 0.0,
                    x_pt: None,
                    sangria_pt: 0.0,
                },
                536.0,
            ),
        ];
        let (n, pies) = anclar_lado_a_lado(&mut bloques, &pag, margenes(), 1.25, 6.0, &Config::default());
        assert_eq!(n, 1, "una figura anclada");
        assert_eq!(pies, 1, "el pie solapado en tabla se ancla");
        let cuadro = bloques
            .iter()
            .find(|(b, _)| matches!(b, Bloque::CuadroTexto { .. }))
            .expect("falta el cuadro de texto del pie");
        if let Bloque::CuadroTexto {
            parrafos, ancho_pt, ..
        } = &cuadro.0
        {
            let texto: String = parrafos[0]
                .corridas
                .iter()
                .map(|c| c.texto.as_str())
                .collect();
            assert!(
                texto.contains("debido a la ruptura"),
                "el cuadro reúne la continuación de la tabla: {:?}",
                texto
            );
            assert!(
                (*ancho_pt - 263.6).abs() < 0.5,
                "ancho cuadro: {:.1}",
                ancho_pt
            );
        }
        // La celda del pie quedó vacía y las de cuerpo intactas.
        let tabla = bloques
            .iter()
            .find(|(b, _)| matches!(b, Bloque::Tabla { .. }))
            .expect("falta la tabla");
        if let Bloque::Tabla { filas, .. } = &tabla.0 {
            assert!(
                filas[0][1].lineas.is_empty(),
                "la celda del pie se vació"
            );
            assert!(
                !filas[0][0].lineas.is_empty() && !filas[1][0].lineas.is_empty(),
                "las celdas de cuerpo quedan"
            );
        }
    }

    fn rectangulo_columna(
        x: f32,
        y: f32,
        ancho: f32,
        alto: f32,
        pintado: Option<(f32, f32, f32, f32)>,
    ) -> (Bloque, f32) {
        (
            Bloque::Forma {
                forma: FormaNativa::Rectangulo,
                x_pt: x,
                y_pt: y,
                ancho_pt: ancho,
                alto_pt: alto,
                grosor_pt: 0.0,
                color_trazo: (0, 0, 0),
                color_relleno: Some((0x19, 0x48, 0xA0)),
                con_trazo: false,
                anclado: false,
                detras: false,
                ancla_parrafo: false,
                rect_original: pintado,
                polilineas: vec![],
                espacio_antes_pt: 0.0,
                texto_dentro: Vec::new(),
                de_racimo: false,
            punteado: None,
            },
            y,
        )
    }

    fn leyenda_sombreada(texto: &str, y: f32, fin_y: f32) -> (Bloque, f32) {
        (
            Bloque::Parrafo {
                corridas: vec![corrida(texto, 7.2)],
                estilo: Estilo::Normal,
                lista: None,
                espacio_antes_pt: 0.0,
                espacio_despues_pt: 0.0,
                centrado: false,
                justificado: false,
                colgante_pt: 0.0,
                sangria_derecha_pt: None,
                alineacion_derecha: false,
                sombreado: Some("1948A0".to_string()),
                capitular: None,
                sangria_izquierda_pt: None,
                keep_next: false,
                titulo_por_rol: false,
                fin: (fin_y, 7.2),
                paso_linea_pt: 10.0,
                borde_inferior: None,
                linea_exacta_panel: false,
            },
            y,
        )
    }

    #[test]
    fn fondo_de_figura_se_recorta_al_grupo_y_se_ancla_a_parrafo() {
        // (v0.43, Trabajador B) Geometría de la Fig 47.4 del Cosmos
        // (columna derecha, rectángulo azul de 368.8 pt para un grupo
        // de ~76 pt): el fondo se recorta al tramo del grupo, se
        // mueve tras la apertura de la sección y se ancla a su
        // párrafo portador, para no tapar el cuerpo reabierto.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            rectangulo_columna(406.8, 73.6, 205.9, 368.8, Some((406.8, 73.6, 612.7, 442.4))),
            imagen_en_linea(180.0, 163.1, 57.0),
            leyenda_sombreada("Figura 47.4. Prueba.", 240.0, 250.0),
        ];
        let n =
            recoger_figuras_en_columna(&mut bloques, 612.0, 792.0, (53.0, 51.0, 53.0, 53.0));
        assert_eq!(n, 1);
        // El rectángulo: anclado detrás, a párrafo, recortado al
        // grupo (de la foto en 180 a la última línea del pie en
        // 250 + 6 = 256): alto 76, no 368.8.
        let rect = bloques
            .iter()
            .find(|(b, _)| matches!(b, Bloque::Forma { .. }))
            .expect("el fondo sigue en los bloques");
        if let Bloque::Forma {
            x_pt,
            y_pt,
            alto_pt,
            anclado,
            detras,
            ancla_parrafo,
            ..
        } = &rect.0
        {
            assert!(*anclado && *detras && *ancla_parrafo);
            assert!((*x_pt - 406.8).abs() < 0.1, "x_pt={}", x_pt);
            assert!((*y_pt - 180.0).abs() < 0.1, "y_pt={} (recortado arriba)", y_pt);
            assert!((*alto_pt - 76.0).abs() < 0.5, "alto_pt={} (recortado abajo)", alto_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", rect.0);
        }
        // El rectángulo es el primer bloque tras la apertura de la
        // sección de 1 columna (su portador es el primer párrafo
        // del grupo).
        let pos_rect = bloques
            .iter()
            .position(|(b, _)| matches!(b, Bloque::Forma { .. }))
            .unwrap();
        assert!(
            matches!(&bloques[pos_rect - 1].0, Bloque::CambioColumnas { num: 1, .. }),
            "el fondo va tras la apertura del grupo, no antes"
        );
    }

    #[test]
    fn cajas_fondos_anclados_solo_rectangulos_con_relleno() {
        // (v0.48, W2) REGLA 1: un rectángulo sólido anclado es
        // fondo real para el post-pase de texto claro; sin anclar
        // o sin relleno no es caja de fondo.
        let mut fondo = rectangulo_columna(0.0, 73.6, 205.9, 475.2, None).0;
        if let Bloque::Forma { anclado, .. } = &mut fondo {
            *anclado = true;
        }
        let mut sin_relleno = rectangulo_columna(300.0, 73.6, 205.9, 100.0, None).0;
        if let Bloque::Forma {
            anclado,
            color_relleno,
            ..
        } = &mut sin_relleno
        {
            *anclado = true;
            *color_relleno = None;
        }
        let sin_anclar = rectangulo_columna(0.0, 200.0, 100.0, 50.0, None).0;
        let bloques = vec![(fondo, 73.6), (sin_relleno, 73.6), (sin_anclar, 200.0)];
        assert_eq!(
            cajas_fondos_anclados(&bloques),
            vec![(0.0, 73.6, 205.9, 548.8)]
        );
    }

    #[test]
    fn panel_de_figura_vuelve_a_su_borde_medido() {
        // (v0.48, W2) REGLA 2, Fig 15.4: foto (110–287) + pie
        // (300–330) sobre columna azul pintada hasta 548.8; el
        // recorte lo deja en 226 pt y la zona bajo el grupo no
        // trae texto, así que el anclaje devuelve el panel a su
        // borde medido: alto 548.8 − 110 = 438.8, con el mismo dy
        // (110 − 300 + 1 + 8,2 de ascenso REGLA D, v0.49, W4
        // = −180,8; antes −183,24 con el 0,8 × 7,2 = 5,76).
        let mut bloques: Vec<(Bloque, f32)> = vec![
            rectangulo_columna(0.0, 73.6, 205.9, 475.2, Some((0.0, 73.6, 205.9, 548.8))),
            imagen_en_linea(110.0, 339.0, 177.0),
            leyenda_sombreada("Figura 15.4. Titán.", 300.0, 330.0),
        ];
        assert_eq!(
            recoger_figuras_en_columna(&mut bloques, 612.0, 792.0, (53.0, 51.0, 53.0, 53.0)),
            1
        );
        let (_, _, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(reanclados, 1);
        let rect = bloques
            .iter()
            .find(|(b, _)| matches!(b, Bloque::Forma { .. }))
            .expect("el fondo sigue en los bloques");
        if let Bloque::Forma {
            y_pt, alto_pt, ..
        } = &rect.0
        {
            assert!((*alto_pt - 438.8).abs() < 0.5, "alto_pt={} (panel medido)", alto_pt);
            assert!((*y_pt + 180.8).abs() < 0.5, "dy={} (borde superior igual)", y_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", rect.0);
        }
    }

    #[test]
    fn texto_bajo_el_panel_no_bloquea_su_devolucion() {
        // (v0.48, W2) REGLA 2, Fig 15.4 real: un folio y un cuerpo
        // bajo el panel (por debajo de su borde medido) no caen sobre
        // el azul — solo bloquea el texto dentro de la franja que la
        // devolución pintaría de nuevo.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            rectangulo_columna(0.0, 73.6, 205.9, 475.2, Some((0.0, 73.6, 205.9, 548.8))),
            imagen_en_linea(110.0, 339.0, 177.0),
            leyenda_sombreada("Figura 15.4. Titán.", 300.0, 330.0),
            parrafo("80", 600.0, 608.0, 9.5, 12.0),
        ];
        assert_eq!(
            recoger_figuras_en_columna(&mut bloques, 612.0, 792.0, (53.0, 51.0, 53.0, 53.0)),
            1
        );
        let (_, _, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(reanclados, 1);
        let rect = bloques
            .iter()
            .find(|(b, _)| matches!(b, Bloque::Forma { .. }))
            .expect("el fondo sigue en los bloques");
        if let Bloque::Forma { alto_pt, .. } = &rect.0 {
            assert!((*alto_pt - 438.8).abs() < 0.5, "alto_pt={} (panel medido)", alto_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", rect.0);
        }
    }

    #[test]
    fn panel_con_texto_debajo_no_se_devuelve() {
        // (v0.48, W2) REGLA 2, Fig 47.4: mismo panel que en 15.4
        // pero con cuerpo bajo el grupo en su mismo ancho — el fondo
        // se re-ancla a su pie como en v0.47, pero su panel NO se
        // devuelve: el alto queda recortado al contenido (el cuerpo
        // reabierto fluiría sobre el azul).
        let mut bloques: Vec<(Bloque, f32)> = vec![
            rectangulo_columna(406.8, 73.6, 205.9, 368.8, Some((406.8, 73.6, 612.7, 442.4))),
            imagen_en_linea(180.0, 163.1, 57.0),
            leyenda_sombreada("Figura 47.4. Prueba.", 240.0, 250.0),
            parrafo("Evidencias observacionales.", 300.0, 310.0, 9.5, 12.0),
        ];
        assert_eq!(
            recoger_figuras_en_columna(&mut bloques, 612.0, 792.0, (53.0, 51.0, 53.0, 53.0)),
            1
        );
        let (_, _, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(reanclados, 1, "se re-ancla a su pie, sin devolver el panel");
        let rect = bloques
            .iter()
            .find(|(b, _)| matches!(b, Bloque::Forma { .. }))
            .expect("el fondo sigue en los bloques");
        if let Bloque::Forma { alto_pt, .. } = &rect.0 {
            assert!((*alto_pt - 76.0).abs() < 0.5, "alto_pt={} (recorte intacto)", alto_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", rect.0);
        }
    }

    #[test]
    fn cuerpo_de_otra_columna_no_recorta_el_borde_superior() {
        // (v0.48, W2) REGLA 2, Fig 47.4 real: el cuerpo de la otra
        // columna (y 200–220, dentro del tramo del fondo) va DESPUÉS
        // del pie en la lista: en el Word fluye bajo el pie, no
        // bajo el panel, así que no recorta el borde superior — el
        // fondo conserva su alto de grupo (76 pt) y solo el cuerpo
        // bajo el grupo (300–310) impide devolver el panel.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            rectangulo_columna(406.8, 73.6, 205.9, 368.8, Some((406.8, 73.6, 612.7, 442.4))),
            imagen_en_linea(180.0, 163.1, 57.0),
            leyenda_sombreada("Figura 47.4. Prueba.", 240.0, 250.0),
            parrafo("Evidencias observacionales.", 300.0, 310.0, 9.5, 12.0),
            parrafo("Cuerpo de la otra columna.", 200.0, 220.0, 9.5, 12.0),
        ];
        assert_eq!(
            recoger_figuras_en_columna(&mut bloques, 612.0, 792.0, (53.0, 51.0, 53.0, 53.0)),
            1
        );
        let (_, _, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(reanclados, 1, "se re-ancla a su pie, sin recortar arriba");
        let rect = bloques
            .iter()
            .find(|(b, _)| matches!(b, Bloque::Forma { .. }))
            .expect("el fondo sigue en los bloques");
        if let Bloque::Forma { alto_pt, .. } = &rect.0 {
            assert!((*alto_pt - 76.0).abs() < 0.5, "alto_pt={} (borde superior intacto)", alto_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", rect.0);
        }
    }

    #[test]
    fn barra_de_pie_sola_no_devuelve_su_panel() {
        // (v0.48, W2) REGLA 2, Fig 47.3: fondo que solo cubre su
        // pie (la figurita emparejada queda justo sobre el pie, sin
        // foto sobre él): se re-ancla a su pie como en v0.47, pero
        // su panel NO se devuelve — es una barra de pie, no un panel
        // de figura (el pie cae al pie de la página en LO y el panel
        // bajaría fuera de ella).
        let mut bloques: Vec<(Bloque, f32)> = vec![
            rectangulo_columna(406.8, 73.6, 205.9, 368.8, Some((406.8, 73.6, 612.7, 442.4))),
            imagen_en_linea(235.0, 50.0, 5.0),
            leyenda_sombreada("Figura 47.3. Prueba.", 240.0, 268.0),
        ];
        assert_eq!(
            recoger_figuras_en_columna(&mut bloques, 612.0, 792.0, (53.0, 51.0, 53.0, 53.0)),
            1
        );
        let (_, _, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(reanclados, 1, "se re-ancla a su pie, sin devolver el panel");
        let rect = bloques
            .iter()
            .find(|(b, _)| matches!(b, Bloque::Forma { .. }))
            .expect("el fondo sigue en los bloques");
        if let Bloque::Forma { alto_pt, .. } = &rect.0 {
            assert!((*alto_pt - 39.0).abs() < 0.5, "alto_pt={} (recorte intacto)", alto_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", rect.0);
        }
    }

    #[test]
    fn panel_con_cuerpo_sobre_el_pie_no_sube_a_la_foto() {
        // (v0.48, W2) REGLA 2, Fig 47.3 real: foto ancha (180–357)
        // + cuerpo bajo la foto (340–355, antes del pie en la
        // lista, como en la página) + pie (368–390) sobre columna
        // azul pintada hasta 442.4, y cuerpo bajo el grupo
        // (400–420): sin el recorte a su tramo el fondo llegaba a
        // la foto (alto 216) y cubría los finales de renglón del
        // cuerpo. El interior con texto recorta el borde superior
        // al pie (368 − 7.2 − 2) y el fondo queda en barra de
        // ~37 pt, como en v0.47.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            rectangulo_columna(406.8, 73.6, 205.9, 368.8, Some((406.8, 73.6, 612.7, 442.4))),
            imagen_en_linea(180.0, 340.0, 177.0),
            parrafo("Cuerpo bajo la foto.", 340.0, 355.0, 9.5, 12.0),
            leyenda_sombreada("Figura 47.3. Prueba.", 368.0, 390.0),
            parrafo("Cuerpo bajo el grupo.", 400.0, 420.0, 9.5, 12.0),
        ];
        assert_eq!(
            recoger_figuras_en_columna(&mut bloques, 612.0, 792.0, (53.0, 51.0, 53.0, 53.0)),
            1
        );
        let (_, _, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(reanclados, 1, "se re-ancla a su pie, en barra");
        let rect = bloques
            .iter()
            .find(|(b, _)| matches!(b, Bloque::Forma { .. }))
            .expect("el fondo sigue en los bloques");
        if let Bloque::Forma { alto_pt, .. } = &rect.0 {
            assert!((*alto_pt - 37.2).abs() < 1.0, "alto_pt={} (barra, no panel)", alto_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", rect.0);
        }
    }

    #[test]
    fn franja_vacia_se_pregunta_al_pdf_no_al_parrafo() {
        // (v0.48, W2) REGLA 2, Fig 15.4 real: el crédito «Fuente:
        // NASA/ESA/ASI.» es un párrafo de una línea sin sangría
        // (se modela a ancho completo, de 53 a 561 pt) y cae en la
        // franja bajo el grupo — sin sus fragmentos medidos
        // bloquearía la devolución; con ellos (x 407–484, fuera
        // del panel) no bloquea y el panel vuelve a su borde
        // medido (alto 438.8). Una línea sola medida DENTRO de la
        // franja sí la bloquea, y el panel queda recortado (226).
        let fixture = |fuente: bool| {
            let mut v = vec![
                rectangulo_columna(0.0, 73.6, 205.9, 475.2, Some((0.0, 73.6, 205.9, 548.8))),
                imagen_en_linea(110.0, 339.0, 177.0),
                leyenda_sombreada("Figura 15.4. Titán.", 300.0, 330.0),
            ];
            if fuente {
                v.push(parrafo("Fuente: NASA/ESA/ASI.", 490.7, 492.8, 7.0, 10.0));
            } else {
                v.push(parrafo("Cuerpo bajo el panel.", 450.0, 460.0, 9.5, 12.0));
            }
            v
        };
        let alto_panel = |bloques: &[(Bloque, f32)]| -> f32 {
            let rect = bloques
                .iter()
                .find(|(b, _)| matches!(b, Bloque::Forma { .. }))
                .expect("el fondo sigue en los bloques");
            if let Bloque::Forma { alto_pt, .. } = &rect.0 {
                *alto_pt
            } else {
                panic!("se esperaba Forma, hay {:?}", rect.0);
            }
        };
        let cajas_fuera = [(407.0, 484.0, 483.7, 492.8)];
        let mut bloques = fixture(true);
        assert_eq!(
            recoger_figuras_en_columna(&mut bloques, 612.0, 792.0, (53.0, 51.0, 53.0, 53.0)),
            1
        );
        let (_, _, reanclados) = anclar_a_parrafo(
            &mut bloques,
            (53.0, 51.0, 53.0, 53.0),
            612.0,
            Some(&cajas_fuera),
            false,
        );
        assert_eq!(reanclados, 1);
        assert!(
            (alto_panel(&bloques) - 438.8).abs() < 0.5,
            "alto_pt={} (panel medido)",
            alto_panel(&bloques)
        );
        let cajas_dentro = [(60.0, 150.0, 450.0, 460.0)];
        let mut bloques = fixture(false);
        assert_eq!(
            recoger_figuras_en_columna(&mut bloques, 612.0, 792.0, (53.0, 51.0, 53.0, 53.0)),
            1
        );
        let (_, _, reanclados) = anclar_a_parrafo(
            &mut bloques,
            (53.0, 51.0, 53.0, 53.0),
            612.0,
            Some(&cajas_dentro),
            false,
        );
        assert_eq!(reanclados, 1, "se re-ancla a su pie, sin devolver el panel");
        assert!(
            (alto_panel(&bloques) - 226.0).abs() < 0.5,
            "alto_pt={} (recorte intacto)",
            alto_panel(&bloques)
        );
    }

    #[test]
    fn figura_mas_ancha_que_la_columna_viaja_con_su_pie() {
        // (v0.43, Trabajador B) Fig 15.4 del Cosmos: la foto (339 pt)
        // es más ancha que la columna azul (205.9) y antes quedaba
        // fuera de la envoltura de 1 columna: la foto caía en una
        // página y el pie solo en la siguiente, con el bloque azul
        // vacío. Ahora la foto entra en la envoltura con su pie
        // (conserva su tamaño, sin sangrías).
        let mut bloques: Vec<(Bloque, f32)> = vec![
            rectangulo_columna(0.0, 73.6, 205.9, 475.2, Some((0.0, 73.6, 205.9, 548.8))),
            imagen_en_linea(110.0, 339.0, 177.0),
            leyenda_sombreada("Figura 15.4. Titán.", 300.0, 330.0),
        ];
        let n =
            recoger_figuras_en_columna(&mut bloques, 612.0, 792.0, (53.0, 51.0, 53.0, 53.0));
        assert_eq!(n, 1);
        // La foto está entre la apertura y el cierre de la sección
        // de 1 columna.
        let pos_foto = bloques
            .iter()
            .position(|(b, _)| matches!(b, Bloque::Imagen { .. }))
            .expect("la foto sigue en los bloques");
        let pos_apertura = bloques
            .iter()
            .position(|(b, y)| {
                matches!(b, Bloque::CambioColumnas { num: 1, .. }) && *y < 110.0
            })
            .expect("falta la apertura del grupo");
        let pos_cierre = bloques
            .iter()
            .position(|(b, y)| {
                matches!(b, Bloque::CambioColumnas { num: 1, .. }) && *y > 300.0
            })
            .expect("falta el cierre del grupo");
        assert!(
            pos_apertura < pos_foto && pos_foto < pos_cierre,
            "la foto va dentro de la sección del grupo"
        );
        // La foto conserva su ancho (no se estrecha a la columna).
        if let Bloque::Imagen { ancho_pt, .. } = &bloques[pos_foto].0 {
            assert!((*ancho_pt - 339.0).abs() < 0.1, "ancho_pt={}", ancho_pt);
        }
    }

    #[test]
    fn anclar_a_parrafo_convierte_a_desplazamientos_y_reserva_hueco() {
        // (v0.43, Trabajador B) Dos fotos ancladas a párrafo en la
        // misma racha (Fig 47.2: pila vertical) + su pie debajo: las
        // fotos pasan a desplazamientos desde el margen y desde la
        // racha, y se inserta un espaciador hasta el pie.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            imagen_anclada(219.9, 360.0, 163.7, 93.3),
            imagen_anclada(219.5, 456.7, 164.4, 93.3),
            parrafo("Figura 47.2. Evolución.", 570.0, 590.0, 7.2, 10.0),
        ];
        for (b, _) in bloques.iter_mut().take(2) {
            if let Bloque::ImagenAnclada { ancla_parrafo, .. } = b {
                *ancla_parrafo = true;
            }
        }
        let (n, huecos, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(n, 2);
        assert_eq!(huecos, 1);
        assert_eq!(reanclados, 0, "sin fondos, nada que re-anclar");
        // dx desde el margen izquierdo (53): 219.9-53=166.9;
        // dy desde la racha (360): 0 y 96.7.
        if let Bloque::ImagenAnclada { x_pt, y_pt, .. } = &bloques[0].0 {
            assert!((*x_pt - 166.9).abs() < 0.1, "dx={}", x_pt);
            assert!((*y_pt - 0.0).abs() < 0.1, "dy={}", y_pt);
        } else {
            panic!("se esperaba ImagenAnclada, hay {:?}", bloques[0].0);
        }
        if let Bloque::ImagenAnclada { x_pt, y_pt, .. } = &bloques[1].0 {
            assert!((*x_pt - 166.5).abs() < 0.1, "dx={}", x_pt);
            assert!((*y_pt - 96.7).abs() < 0.1, "dy={}", y_pt);
        } else {
            panic!("se esperaba ImagenAnclada, hay {:?}", bloques[1].0);
        }
        // El espaciador va tras la racha, antes del pie, con el
        // hueco medido: pie en 570 - racha en 360 - 1 = 209.
        assert!(
            matches!(&bloques[2].0, Bloque::Espaciador { alto_pt } if (*alto_pt - 209.0).abs() < 0.1),
            "espaciador: {:?}",
            bloques[2].0
        );
        assert!(matches!(&bloques[3].0, Bloque::Parrafo { .. }));
    }

    #[test]
    fn anclar_a_parrafo_paga_el_antes_medido_de_la_forma() {
        // (v0.83, R114) Forma suelta centrada con hueco anterior
        // medido (antes=22) anclada a párrafo, con texto debajo:
        // el antes se paga como espaciador delante del portador y
        // se descuenta del espaciador de reserva, sin cambiar el
        // flujo neto.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            parrafo("Subtítulo", 242.0, 246.0, 15.0, 18.0),
            (
                Bloque::Forma {
                    forma: FormaNativa::Elipse,
                    x_pt: 146.0,
                    y_pt: 296.0,
                    ancho_pt: 203.0,
                    alto_pt: 56.0,
                    grosor_pt: 0.0,
                    color_trazo: (0x7B, 0x1E, 0x3A),
                    color_relleno: Some((0x7B, 0x1E, 0x3A)),
                    con_trazo: false,
                    anclado: true,
                    detras: false,
                    ancla_parrafo: true,
                    rect_original: None,
                    polilineas: vec![],
                    espacio_antes_pt: 22.0,
                    texto_dentro: Vec::new(),
                    de_racimo: false,
                    punteado: None,
                },
                296.0,
            ),
            parrafo("Precios", 416.0, 419.0, 11.0, 13.0),
        ];
        let (_, huecos, _) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 595.0, None, false);
        assert_eq!(huecos, 2, "espaciador antes + reserva reducida");
        assert!(
            matches!(&bloques[1].0, Bloque::Espaciador { alto_pt } if (*alto_pt - 22.0).abs() < 0.1),
            "antes pagado: {:?}",
            bloques[1].0
        );
        assert!(matches!(&bloques[2].0, Bloque::Forma { .. }));
        // Reserva: 416 - 296 - 1 - 22 = 97.
        assert!(
            matches!(&bloques[3].0, Bloque::Espaciador { alto_pt } if (*alto_pt - 97.0).abs() < 0.1),
            "reserva: {:?}",
            bloques[3].0
        );
    }

    #[test]
    fn anclar_a_parrafo_no_reserva_para_texto_lateral() {
        // (v0.43, Trabajador B) El bloque siguiente a la racha es
        // texto lateral (su y cae dentro del alto de la foto: va al
        // lado, no debajo): no se reserva hueco, para no empujar el
        // texto bajo la foto.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            imagen_anclada(0.0, 180.0, 390.9, 283.3),
            parrafo("Titán, al descubierto", 200.0, 210.0, 10.0, 12.0),
        ];
        for (b, _) in bloques.iter_mut().take(1) {
            if let Bloque::ImagenAnclada { ancla_parrafo, .. } = b {
                *ancla_parrafo = true;
            }
        }
        let (n, huecos, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(n, 1);
        assert_eq!(huecos, 0, "el texto lateral no reserva hueco");
        assert_eq!(reanclados, 0, "sin fondos, nada que re-anclar");
        assert_eq!(bloques.len(), 2, "sin espaciador");
        // dx negativo (la foto empieza en el borde de la página, a
        // la izquierda del margen): 0 - 53 = -53.
        if let Bloque::ImagenAnclada { x_pt, y_pt, .. } = &bloques[0].0 {
            assert!((*x_pt + 53.0).abs() < 0.1, "dx={}", x_pt);
            assert!((*y_pt - 0.0).abs() < 0.1, "dy={}", y_pt);
        } else {
            panic!("se esperaba ImagenAnclada, hay {:?}", bloques[0].0);
        }
    }

    #[test]
    fn anclar_a_parrafo_cuadro_texto_propia_racha_y_reserva_hueco() {
        // (v0.53) El demo: rectángulo centrado + cuadro de texto en
        // una racha de portadores, con el párrafo de cuerpo debajo.
        // (v0.59, R7) La racha abre la página (ningún párrafo de
        // cuerpo la precede), así que forma y cuadro salen en línea,
        // sin convertir a dx/dy y sin espaciador: en línea ocupan su
        // sitio en el flujo y Word ya no los recorta ni los deja
        // invisibles al final de la página del portador.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            (
                Bloque::Forma {
                    forma: FormaNativa::Rectangulo,
                    x_pt: 184.0,
                    y_pt: 100.0,
                    ancho_pt: 227.0,
                    alto_pt: 85.0,
                    grosor_pt: 0.0,
                    color_trazo: (0x2E, 0x75, 0xB6),
                    color_relleno: Some((0x2E, 0x75, 0xB6)),
                    con_trazo: false,
                    anclado: true,
                    detras: false,
                    ancla_parrafo: true,
                    rect_original: None,
                    polilineas: vec![],
                    espacio_antes_pt: 0.0,
                    texto_dentro: Vec::new(),
                    de_racimo: false,
                punteado: None,
                },
                100.0,
            ),
            (
                Bloque::CuadroTexto {
                    x_pt: 128.0,
                    y_pt: 280.0,
                    ancho_pt: 341.0,
                    alto_pt: 71.0,
                    parrafos: vec![ParrafoTexto {
                        corridas: vec![corrida("Texto dentro de un cuadro", 10.0)],
                        estilo: Estilo::Normal,
                        lista: None,
                        centrado: true,
                    }],
                    borde: None,
                    relleno: None,
                    sobre_foto: false,
                    rotacion_grados: 0.0,
                    ancla_parrafo: true,
                    anclado: true,
                    espacio_antes_pt: 0.0,
                    radio_pt: 0.0,
                },
                280.0,
            ),
            parrafo("Las cuatro formas son vectores", 380.0, 392.0, 10.0, 12.0),
        ];
        let (n, huecos, reanclados) =
            anclar_a_parrafo(&mut bloques, (57.0, 57.0, 57.0, 57.0), 595.0, None, false);
        assert_eq!(n, 2, "forma + cuadro convertidos a en línea");
        assert_eq!(huecos, 0, "en línea no se reserva hueco");
        assert_eq!(reanclados, 0, "sin fondos, nada que re-anclar");
        assert_eq!(bloques.len(), 3, "forma + cuadro + párrafo");
        // La forma: en línea, con sus coordenadas del PDF intactas
        // (la sangría y el antes se miden después, en flujo).
        if let Bloque::Forma {
            x_pt,
            y_pt,
            anclado,
            ..
        } = &bloques[0].0
        {
            assert!(!anclado, "la forma sale en línea");
            assert!((*x_pt - 184.0).abs() < 0.1, "x={}", x_pt);
            assert!((*y_pt - 100.0).abs() < 0.1, "y={}", y_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", bloques[0].0);
        }
        // El cuadro: su propia racha, en línea, con su y intacta.
        if let Bloque::CuadroTexto {
            x_pt,
            y_pt,
            anclado,
            ..
        } = &bloques[1].0
        {
            assert!(!anclado, "el cuadro sale en línea");
            assert!((*x_pt - 128.0).abs() < 0.1, "x={}", x_pt);
            assert!((*y_pt - 280.0).abs() < 0.1, "y={}", y_pt);
        } else {
            panic!("se esperaba CuadroTexto, hay {:?}", bloques[1].0);
        }
        assert!(matches!(&bloques[2].0, Bloque::Parrafo { .. }));
    }

    fn fondo_anclado(x: f32, y: f32, ancho: f32, alto: f32, lista_y: f32) -> (Bloque, f32) {
        (
            Bloque::Forma {
                forma: FormaNativa::Rectangulo,
                x_pt: x,
                y_pt: y,
                ancho_pt: ancho,
                alto_pt: alto,
                grosor_pt: 0.0,
                color_trazo: (0, 0, 0),
                color_relleno: Some((0x19, 0x48, 0xA0)),
                con_trazo: false,
                anclado: true,
                detras: true,
                ancla_parrafo: true,
                rect_original: None,
                polilineas: vec![],
                espacio_antes_pt: 0.0,
                texto_dentro: Vec::new(),
                de_racimo: false,
            punteado: None,
            },
            lista_y,
        )
    }

    fn es_fondo(b: &Bloque) -> bool {
        matches!(
            b,
            Bloque::Forma {
                anclado: true,
                detras: true,
                ancla_parrafo: true,
                ..
            }
        )
    }

    #[test]
    fn fondo_barra_pie_se_reancla_a_su_pie() {
        // (v0.47, WA) Fig 47.3 del Cosmos: la barra azul (205×37)
        // es el fondo de su pie; su portador es el grupo (la foto
        // en 122) y su dy desde ahí (178) la descolocaba en LO.
        // Re-anclada al pie, el fondo viaja justo antes del pie
        // con dy = borde del fondo − primera línea del pie (0)
        // + 1 pt del portador + ascenso de la primera línea del
        // pie (10,0 − 0,25 × 7,2 = 8,2; v0.49, W4, REGLA D: paso
        // 10,0 ≥ 1,2 × 7,2, interlineado exacto) = 9,2: el borde
        // superior del fondo queda donde el PDF lo pone respecto
        // a la primera línea del pie.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            fondo_anclado(406.8, 300.0, 205.9, 36.8, 122.0),
            imagen_en_linea(122.0, 340.1, 177.3),
            parrafo("presentaran una densidad", 310.0, 322.0, 10.0, 12.0),
            leyenda_sombreada("Figura 47.3. Mapa.", 300.0, 330.0),
        ];
        let (n, huecos, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(n, 1);
        assert_eq!(huecos, 0);
        assert_eq!(reanclados, 1);
        // El fondo queda justo antes del pie.
        let pos_fondo = bloques.iter().position(|(b, _)| es_fondo(b)).unwrap();
        let pos_pie = bloques
            .iter()
            .position(|(b, _)| es_pie_figura(b))
            .unwrap();
        assert_eq!(pos_fondo + 1, pos_pie, "el fondo va justo antes del pie");
        if let Bloque::Forma { x_pt, y_pt, .. } = &bloques[pos_fondo].0 {
            assert!((*x_pt - 353.8).abs() < 0.1, "dx={}", x_pt);
            assert!((*y_pt - 9.2).abs() < 0.1, "dy={}", y_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", bloques[pos_fondo].0);
        }
    }

    #[test]
    fn fondo_alto_se_reancla_con_dy_negativo() {
        // (v0.47, WA) Fig 15.4 del Cosmos: el fondo alto (205×321)
        // cubre foto + pie; anclado al pie, su dy es negativo
        // (100 − 384 = −284, + 1 pt del portador + 8,2 de ascenso
        // (v0.49, W4, REGLA D) = −274,8): el fondo empieza 274,8
        // pt por encima del pie y termina en su borde inferior.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            fondo_anclado(0.0, 100.0, 205.9, 321.2, 100.0),
            imagen_en_linea(100.0, 390.9, 283.3),
            parrafo("Titán, al descubierto", 200.0, 210.0, 10.0, 12.0),
            leyenda_sombreada("Figura 15.4. Concepción.", 384.0, 414.0),
        ];
        // (v0.48, W2) El título está en la otra columna (x 407–484
        // en el PDF): sin su caja medida, el modelo de bloque (ancho
        // completo) lo pondría bajo el panel y el chequeo de
        // interior recortaría el fondo. La caja lo exonera.
        let cajas_titulo = [(407.0, 484.0, 190.0, 213.0)];
        let (_n, _huecos, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, Some(&cajas_titulo), false);
        assert_eq!(reanclados, 1);
        let pos_fondo = bloques.iter().position(|(b, _)| es_fondo(b)).unwrap();
        if let Bloque::Forma { x_pt, y_pt, .. } = &bloques[pos_fondo].0 {
            assert!((*x_pt + 53.0).abs() < 0.1, "dx={}", x_pt);
            assert!((*y_pt + 274.8).abs() < 0.1, "dy={}", y_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", bloques[pos_fondo].0);
        }
        // El fondo queda justo antes del pie.
        assert!(matches!(&bloques[pos_fondo + 1].0, Bloque::Parrafo { .. }));
    }

    #[test]
    fn fondo_con_pie_con_espacio_antes_suma_su_hueco() {
        // (v0.47, WA) Fig 15.4 real: el pie lleva 68 pt de
        // espacio-antes (el hueco del PDF entre el cuerpo y el
        // pie); LibreOffice lo interpone entre el portador y el
        // texto del pie, así que el dy lo suma: −284 + 1 + 68 +
        // 8,2 = −206,8 (ascenso REGLA D, v0.49, W4). Sin ese
        // término el fondo quedaba 68 pt por encima del pie.
        // (El cuerpo anterior tiene espacio-después 0, así que
        // no hay colapso que compensar.)
        let mut bloques: Vec<(Bloque, f32)> = vec![
            fondo_anclado(0.0, 100.0, 205.9, 321.2, 100.0),
            imagen_en_linea(100.0, 390.9, 283.3),
            parrafo("Titán, al descubierto", 200.0, 210.0, 10.0, 12.0),
            leyenda_sombreada("Figura 15.4. Concepción.", 384.0, 414.0),
        ];
        if let Bloque::Parrafo {
            espacio_antes_pt, ..
        } = &mut bloques[3].0
        {
            *espacio_antes_pt = 68.0;
        }
        // (v0.48, W2) Título en la otra columna (x 407–484): su
        // caja medida lo exonera del chequeo de interior.
        let cajas_titulo = [(407.0, 484.0, 190.0, 213.0)];
        let (_n, _huecos, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, Some(&cajas_titulo), false);
        assert_eq!(reanclados, 1);
        let pos_fondo = bloques.iter().position(|(b, _)| es_fondo(b)).unwrap();
        if let Bloque::Forma { y_pt, .. } = &bloques[pos_fondo].0 {
            assert!((*y_pt + 206.8).abs() < 0.1, "dy={}", y_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", bloques[pos_fondo].0);
        }
    }

    #[test]
    fn fondo_compensa_el_colapso_roto_por_el_portador() {
        // (v0.47, WA) El portador se mete entre el cuerpo (con 30
        // pt de espacio-después) y el pie (con 68 pt de
        // espacio-antes): sin el portador ambos se fundían en 68;
        // con él se sumarían a 98 y el pie bajaría 30 pt. Se
        // compensa quitándole 30 pt al espacio-antes del pie (68
        // → 38): el pie queda donde estaba y el dy se mide con
        // el valor ya compensado: −284 + 1 + 38 + 8,2 = −236,8
        // (ascenso REGLA D, v0.49, W4).
        let mut bloques: Vec<(Bloque, f32)> = vec![
            fondo_anclado(0.0, 100.0, 205.9, 321.2, 100.0),
            imagen_en_linea(100.0, 390.9, 283.3),
            parrafo("Titán, al descubierto", 200.0, 210.0, 10.0, 12.0),
            leyenda_sombreada("Figura 15.4. Concepción.", 384.0, 414.0),
        ];
        if let Bloque::Parrafo {
            espacio_despues_pt, ..
        } = &mut bloques[2].0
        {
            *espacio_despues_pt = 30.0;
        }
        if let Bloque::Parrafo {
            espacio_antes_pt, ..
        } = &mut bloques[3].0
        {
            *espacio_antes_pt = 68.0;
        }
        // (v0.48, W2) Título en la otra columna (x 407–484): su
        // caja medida lo exonera del chequeo de interior.
        let cajas_titulo = [(407.0, 484.0, 190.0, 213.0)];
        let (_n, _huecos, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, Some(&cajas_titulo), false);
        assert_eq!(reanclados, 1);
        let pos_fondo = bloques.iter().position(|(b, _)| es_fondo(b)).unwrap();
        if let Bloque::Forma { y_pt, .. } = &bloques[pos_fondo].0 {
            assert!((*y_pt + 236.8).abs() < 0.1, "dy={}", y_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", bloques[pos_fondo].0);
        }
        // El espacio-antes del pie quedó compensado (68 − 30).
        if let Bloque::Parrafo {
            espacio_antes_pt, ..
        } = &bloques[pos_fondo + 1].0
        {
            assert!((*espacio_antes_pt - 38.0).abs() < 0.1, "antes={}", espacio_antes_pt);
        } else {
            panic!("se esperaba el pie tras el fondo");
        }
    }

    #[test]
    fn fondo_con_espaciador_no_se_mete_entre_portador_y_pie() {
        // (v0.47, WA) El fondo comparte racha con una foto anclada:
        // el bucle reserva el hueco de la foto con un espaciador
        // tras la racha; el fondo re-anclado debe quedar DESPUÉS
        // del espaciador y justo antes del pie, no entre medias.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            imagen_anclada(219.9, 100.0, 163.7, 93.3),
            fondo_anclado(406.8, 250.0, 205.9, 36.8, 100.0),
            leyenda_sombreada("Figura 47.3. Mapa.", 250.0, 280.0),
        ];
        for (b, _) in bloques.iter_mut().take(1) {
            if let Bloque::ImagenAnclada { ancla_parrafo, .. } = b {
                *ancla_parrafo = true;
            }
        }
        let (_n, huecos, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(huecos, 1, "el hueco de la foto se reserva");
        assert_eq!(reanclados, 1);
        let pos_fondo = bloques.iter().position(|(b, _)| es_fondo(b)).unwrap();
        assert!(
            matches!(&bloques[pos_fondo - 1].0, Bloque::Espaciador { .. }),
            "el espaciador va antes del fondo: {:?}",
            bloques[pos_fondo - 1].0
        );
        assert!(matches!(&bloques[pos_fondo + 1].0, Bloque::Parrafo { .. }));
        if let Bloque::Forma { y_pt, .. } = &bloques[pos_fondo].0 {
            // dy = 0 (fondo y pie a la misma altura) + 1 pt del
            // portador + 8,2 de ascenso (v0.49, W4, REGLA D) = 9,2.
            assert!((*y_pt - 9.2).abs() < 0.1, "dy={}", y_pt);
        }
    }

    #[test]
    fn fondo_con_dos_pies_no_se_reancla() {
        // (v0.47, WA) Fondo de grupo con dos pies en su tramo (dos
        // figuras comparten la columna): no se re-ancla a ninguno,
        // conserva su ancla al portador del grupo.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            fondo_anclado(406.8, 100.0, 205.9, 340.0, 100.0),
            leyenda_sombreada("Figura 23.1. Primera.", 200.0, 230.0),
            leyenda_sombreada("Figura 23.2. Segunda.", 400.0, 430.0),
        ];
        let (_n, _huecos, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(reanclados, 0, "dos pies en el tramo: no se toca");
        assert!(es_fondo(&bloques[0].0), "el fondo sigue el primero");
        if let Bloque::Forma { y_pt, .. } = &bloques[0].0 {
            assert!((*y_pt - 0.0).abs() < 0.1, "dy={}", y_pt);
        }
    }

    #[test]
    fn fondo_otra_columna_no_se_reancla() {
        // (v0.47, WA) El pie que coincide en y está en la otra
        // columna (su texto no cae sobre el fondo): no se re-ancla.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            fondo_anclado(0.0, 300.0, 205.9, 36.8, 122.0),
            leyenda_sombreada("Figura 47.3. Mapa.", 300.0, 330.0),
        ];
        if let Bloque::Parrafo {
            sangria_izquierda_pt,
            ..
        } = &mut bloques[1].0
        {
            *sangria_izquierda_pt = Some(353.8);
        }
        let (_n, _huecos, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(reanclados, 0, "el pie es de la otra columna");
        assert!(es_fondo(&bloques[0].0), "el fondo sigue el primero");
    }

    #[test]
    fn fondo_que_no_termina_en_pie_no_se_reancla() {
        // (v0.47, WA) El fondo termina 168 pt por debajo de su pie
        // (su último contenido no es el pie, es una tarjeta): no se
        // re-ancla.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            fondo_anclado(406.8, 100.0, 205.9, 400.0, 100.0),
            leyenda_sombreada("Figura 47.3. Mapa.", 300.0, 330.0),
        ];
        let (_n, _huecos, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(reanclados, 0, "el fondo no termina en el pie");
        assert!(es_fondo(&bloques[0].0), "el fondo sigue el primero");
    }

    fn tabla_minima(lista_y: f32) -> (Bloque, f32) {
        (
            Bloque::Tabla {
                anchos_pt: vec![508.0],
                encabezado: None,
                filas: vec![],
                con_bordes: false,
                bordes_medidos: None,
                titulo: None,
                medidas_fila: vec![],
                relleno_vertical_pt: 0.0,
                x_pt: None,
                sangria_pt: 0.0,
            },
            lista_y,
        )
    }

    #[test]
    fn fondo_recortado_ante_tabla_se_ancla_a_dy_cero() {
        // (v0.48, W1) Fig 23.5 del Cosmos: la banda azul (205×46)
        // es el fondo de su pie, que vive dentro de la tabla
        // estelar que sigue justo después; el recorte la dejó 7,6 pt
        // por debajo de su borde original (81,2 frente a 73,6) y
        // ese dy medido en coordenadas PDF dejaba la primera línea
        // del pie fuera de la banda en LibreOffice (la tabla pone su
        // primera fila justo debajo del portador, sin el hueco del
        // PDF). Anclada a dy=0, la banda empieza en su párrafo y
        // cubre la primera línea.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            fondo_anclado(406.8, 81.2, 205.3, 46.2, 73.6),
            tabla_minima(80.0),
        ];
        let (n, huecos, reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(n, 1);
        assert_eq!(huecos, 0);
        assert_eq!(reanclados, 0, "el pie vive en la tabla, no es pie suelto");
        if let Bloque::Forma { x_pt, y_pt, .. } = &bloques[0].0 {
            assert!((*x_pt - 353.8).abs() < 0.1, "dx={}", x_pt);
            assert!((*y_pt - 0.0).abs() < 0.1, "dy={}", y_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", bloques[0].0);
        }
    }

    #[test]
    fn fondo_recortado_ante_parrafo_conserva_su_dy() {
        // (v0.48, W1) El mismo fondo, pero seguido de texto fluido
        // en vez de una tabla: el flujo sí respeta el hueco medido
        // y el dy del recorte se conserva.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            fondo_anclado(406.8, 81.2, 205.3, 46.2, 73.6),
            parrafo("Cuerpo tras la banda.", 90.0, 102.0, 10.0, 12.0),
        ];
        let (_n, _huecos, _reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        if let Bloque::Forma { y_pt, .. } = &bloques[0].0 {
            assert!((*y_pt - 7.6).abs() < 0.1, "dy={}", y_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", bloques[0].0);
        }
    }

    #[test]
    fn fondo_recortado_grande_ante_tabla_conserva_su_dy() {
        // (v0.48, W1) El fondo está recortado 106 pt (su contenido
        // está lejos, no en la primera fila de la tabla): el dy
        // medido se conserva; solo un recorte pequeño (≤ 12 pt) se
        // ancla a cero.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            fondo_anclado(406.8, 180.0, 205.3, 46.2, 73.6),
            tabla_minima(80.0),
        ];
        let (_n, _huecos, _reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        if let Bloque::Forma { y_pt, .. } = &bloques[0].0 {
            assert!((*y_pt - 106.4).abs() < 0.1, "dy={}", y_pt);
        } else {
            panic!("se esperaba Forma, hay {:?}", bloques[0].0);
        }
    }

    fn dibujo_agrupado(x: f32, y: f32, ancho: f32, alto: f32) -> (Bloque, f32) {
        (
            Bloque::Dibujo {
                medio: 0,
                x_pt: x,
                y_pt: y,
                ancho_pt: ancho,
                alto_pt: alto,
                anclado: true,
                ancla_parrafo: true,
                espacio_antes_pt: 0.0,
            },
            y,
        )
    }

    #[test]
    fn dibujo_agrupado_se_ancla_a_su_parrafo() {
        // (v0.54, REGLA 2) Dos teléfonos de una fila (x 30 y 167,
        // y 352 y 397, 119×255) anclados a su párrafo: dx desde el
        // margen (53) y dy desde la parte superior de la racha
        // (352); el pie más bajo (397 + 255 = 652) reserva un
        // espaciador hasta el párrafo siguiente (700 − 352 − 1).
        let mut bloques: Vec<(Bloque, f32)> = vec![
            parrafo("Texto anterior.", 100.0, 112.0, 10.0, 12.0),
            dibujo_agrupado(30.0, 352.0, 119.0, 255.0),
            dibujo_agrupado(167.0, 397.0, 119.0, 255.0),
            parrafo("Texto siguiente.", 700.0, 712.0, 10.0, 12.0),
        ];
        let (n, huecos, _reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(n, 2, "las dos imágenes agrupadas se convierten");
        assert_eq!(huecos, 1, "un espaciador reserva la altura de la fila");
        if let Bloque::Dibujo { x_pt, y_pt, .. } = &bloques[1].0 {
            assert!((*x_pt + 23.0).abs() < 0.1, "dx del 1º={}", x_pt);
            assert!((*y_pt - 0.0).abs() < 0.1, "dy del 1º={}", y_pt);
        } else {
            panic!("se esperaba Dibujo, hay {:?}", bloques[1].0);
        }
        if let Bloque::Dibujo { x_pt, y_pt, .. } = &bloques[2].0 {
            assert!((*x_pt - 114.0).abs() < 0.1, "dx del 2º={}", x_pt);
            assert!((*y_pt - 45.0).abs() < 0.1, "dy del 2º={}", y_pt);
        } else {
            panic!("se esperaba Dibujo, hay {:?}", bloques[2].0);
        }
        let esp = bloques
            .iter()
            .find(|(b, _)| matches!(b, Bloque::Espaciador { .. }))
            .expect("falta el espaciador");
        if let Bloque::Espaciador { alto_pt } = esp.0 {
            assert!((alto_pt - 347.0).abs() < 0.1, "espaciador={}", alto_pt);
        }
    }

    #[test]
    fn dibujo_sin_agrupar_no_se_ancla_a_parrafo() {
        // Control (v0.54, REGLA 2): un dibujo en línea (no
        // agrupado, no anclado) no se toca: ni conversión ni
        // espaciador, y sus coordenadas quedan intactas.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            parrafo("Texto anterior.", 100.0, 112.0, 10.0, 12.0),
            (
                Bloque::Dibujo {
                    medio: 0,
                    x_pt: 30.0,
                    y_pt: 352.0,
                    ancho_pt: 119.0,
                    alto_pt: 255.0,
                    anclado: false,
                    ancla_parrafo: false,
                    espacio_antes_pt: 0.0,
                },
                352.0,
            ),
            parrafo("Texto siguiente.", 700.0, 712.0, 10.0, 12.0),
        ];
        let (n, huecos, _reanclados) =
            anclar_a_parrafo(&mut bloques, (53.0, 51.0, 53.0, 53.0), 612.0, None, false);
        assert_eq!(n, 0);
        assert_eq!(huecos, 0);
        if let Bloque::Dibujo { x_pt, y_pt, .. } = &bloques[1].0 {
            assert!((*x_pt - 30.0).abs() < 0.1, "x intacta={}", x_pt);
            assert!((*y_pt - 352.0).abs() < 0.1, "y intacta={}", y_pt);
        } else {
            panic!("se esperaba Dibujo, hay {:?}", bloques[1].0);
        }
    }
}

#[cfg(test)]
mod pruebas_folios {
    use super::desfase_modal_folios;

    /// Folios del Cosmos (primeras páginas con folio): 13, 15, 17,
    /// 18, 19, 20... en las páginas 10, 11, 12, 13, 14, 15...
    fn folios_cosmos() -> Vec<(u32, u32)> {
        vec![
            (10, 13),
            (11, 15),
            (12, 17),
            (13, 18),
            (14, 19),
            (15, 20),
            (16, 21),
            (17, 22),
            (18, 23),
            (19, 24),
            (20, 25),
        ]
    }

    #[test]
    fn desfase_modal_ignora_las_primeras_medidas_desviadas() {
        // Las dos primeras medidas (+3, +4) se desvían porque el PDF
        // omite folios de la portada; la moda es +5.
        assert_eq!(desfase_modal_folios(&folios_cosmos()), 5);
    }

    #[test]
    fn desfase_modal_sin_folios_es_cero() {
        assert_eq!(desfase_modal_folios(&[]), 0);
    }

    #[test]
    fn desfase_modal_un_solo_folio_es_su_desfase() {
        assert_eq!(desfase_modal_folios(&[(7, 10)]), 3);
    }

    #[test]
    fn desfase_modal_en_empate_gana_el_mas_temprano() {
        // +2 en las páginas 3 y 4, +5 en las páginas 9 y 10: empate
        // a 2 medidas; gana el +2 (primera aparición anterior).
        let folios = vec![(3, 5), (4, 6), (9, 14), (10, 15)];
        assert_eq!(desfase_modal_folios(&folios), 2);
    }

    #[test]
    fn desfase_modal_solo_mira_las_primeras_veinte() {
        // 20 medidas a +5 y luego 30 a +9: la moda de las primeras
        // 20 es +5 (el cuerpo tardío no mueve el desfase inicial).
        let mut folios: Vec<(u32, u32)> = (1..=20).map(|p| (p, p + 5)).collect();
        folios.extend((21..=50).map(|p| (p, p + 9)));
        assert_eq!(desfase_modal_folios(&folios), 5);
    }
}

#[cfg(test)]
mod pruebas_region_wd {
    use super::*;
    use crate::documento_logico::Celda;
    use crate::pdf_entrada::{Fragmento, ReglaHorizontal, ReglaVertical};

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

    /// Renglón de tabla con dos segmentos (ancla): texto a 100 y a 300.
    fn ancla(izq: &str, der: &str, y: f32) -> Linea {
        linea(
            vec![
                frag(izq, 100.0, y, 10.0, 60.0),
                frag(der, 300.0, y, 10.0, 60.0),
            ],
            y,
            10.0,
        )
    }

    fn regla_h(y: f32, x0: f32, x1: f32) -> ReglaHorizontal {
        ReglaHorizontal { y, x0, x1, color: None, grosor_pt: 0.0 }
    }

    fn regla_v(x: f32, y0: f32, y1: f32) -> ReglaVertical {
        ReglaVertical { x, y0, y1, color: None, grosor_pt: 0.0 }
    }

    fn reconstruir(
        lineas: &[Linea],
        reglas: &[ReglaHorizontal],
        reglas_v: &[ReglaVertical],
    ) -> Vec<(Bloque, f32)> {
        let (bloques, _) = reconstruir_pagina(
            lineas,
            612.0,
            792.0,
            reglas,
            reglas_v,
            &[],
            &[],
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &mut EstadoListas::default(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut None,
            false,
            &Config::default(),
        &[],
            &[],
        );
        bloques
    }

    fn tablas(bloques: &[(Bloque, f32)]) -> Vec<&Bloque> {
        bloques
            .iter()
            .map(|(b, _)| b)
            .filter(|b| matches!(b, Bloque::Tabla { .. }))
            .collect()
    }

    fn texto_celda(celda: &Celda) -> String {
        celda
            .lineas
            .iter()
            .flat_map(|l| l.iter().map(|c| c.texto.as_str()))
            .collect()
    }

    fn texto_tabla(bloque: &Bloque) -> String {
        match bloque {
            Bloque::Tabla {
                encabezado,
                filas,
                ..
            } => {
                let mut t = String::new();
                if let Some(enc) = encabezado {
                    for c in enc {
                        t.push_str(&texto_celda(c));
                        t.push('|');
                    }
                }
                for fila in filas {
                    for c in fila {
                        t.push_str(&texto_celda(c));
                        t.push('|');
                    }
                }
                t
            }
            _ => panic!("se esperaba Tabla"),
        }
    }

    fn texto_parrafos(bloques: &[(Bloque, f32)]) -> Vec<String> {
        bloques
            .iter()
            .filter_map(|(b, _)| match b {
                Bloque::Parrafo { corridas, .. } => Some(
                    corridas
                        .iter()
                        .map(|c| c.texto.as_str())
                        .collect::<Vec<_>>()
                        .join(""),
                ),
                _ => None,
            })
            .collect()
    }

    // ---- WD Fix A: borde superior de marco ----

    /// Bloque superior (SISTEMA/NOMBRE + Campo/Valor) y tabla
    /// (1er/2do) separados por un nivel ancho a y=118.
    fn pagina_marco() -> (Vec<Linea>, Vec<ReglaHorizontal>) {
        let lineas = vec![
            ancla("SISTEMA", "NOMBRE", 100.0),
            ancla("Campo", "Valor", 112.0),
            ancla("1er", "9.5", 130.0),
            ancla("2do", "8.0", 142.0),
        ];
        let reglas = vec![regla_h(118.0, 90.0, 400.0)];
        (lineas, reglas)
    }

    #[test]
    fn wd_fix_a_borde_superior_de_marco_parte_la_region() {
        // (v0.47, WD, Fix A) Un solo nivel ancho (310 pt) entre dos
        // renglones en el que empiezan lados verticales (≥15 pt) sin
        // que ninguno termine es el borde superior de una tabla
        // nueva: la región se parte ahí.
        let (lineas, reglas) = pagina_marco();
        let bloques = reconstruir(
            &lineas,
            &reglas,
            &[
                regla_v(100.0, 118.0, 140.0),
                regla_v(250.0, 118.0, 140.0),
                regla_v(390.0, 118.0, 140.0),
            ],
        );
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 2, "bloques={:?}", bloques);
        assert!(texto_tabla(tabs[0]).contains("SISTEMA"));
        assert!(!texto_tabla(tabs[0]).contains("1er"));
        assert!(texto_tabla(tabs[1]).contains("1er"));
        assert!(texto_tabla(tabs[1]).contains("2do"));
    }

    #[test]
    fn wd_fix_a_lado_que_termina_en_el_nivel_no_es_borde_superior() {
        // (v0.47, WD, Fix A, guarda) Si un lado vertical TERMINA en
        // el nivel, no es el borde superior de un marco nuevo (es una
        // divisoria interior: los lados de arriba terminan y los de
        // abajo empiezan): no se parte.
        let (lineas, reglas) = pagina_marco();
        let bloques = reconstruir(
            &lineas,
            &reglas,
            &[
                regla_v(100.0, 118.0, 140.0),
                regla_v(250.0, 118.0, 140.0),
                regla_v(300.0, 100.0, 118.0),
            ],
        );
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        assert!(texto_tabla(tabs[0]).contains("SISTEMA"));
        assert!(texto_tabla(tabs[0]).contains("1er"));
    }

    #[test]
    fn wd_fix_a_marco_de_una_sola_columna_no_parte() {
        // (v0.47, WD, Fix A, guarda) El marco tiene que ser de una
        // tabla de 2+ columnas: un lado que empieza en el nivel tiene
        // que caer ESTRICTAMENTE DENTRO de su vano. Con solo los dos
        // lados exteriores (en los bordes del nivel) no se parte.
        let (lineas, reglas) = pagina_marco();
        let bloques = reconstruir(
            &lineas,
            &reglas,
            &[regla_v(90.0, 118.0, 140.0), regla_v(400.0, 118.0, 140.0)],
        );
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        assert!(texto_tabla(tabs[0]).contains("SISTEMA"));
        assert!(texto_tabla(tabs[0]).contains("1er"));
    }

    #[test]
    fn wd_cruce_de_hueco_impide_el_corte_por_borde_superior() {
        // (v0.47, WD, guarda de cruce de hueco) Un lado vertical que
        // cruza el hueco entre los dos renglones (empieza por encima
        // del renglón anterior y termina por debajo del siguiente, a
        // la altura de las anclas de la región) ata los dos renglones
        // a la misma rejilla: el nivel es interior a la tabla, no su
        // borde superior. Sin la guarda, el Fix A partiría la región
        // (el Fix A se evalúa antes que la divisoria interna).
        let (lineas, reglas) = pagina_marco();
        let bloques = reconstruir(
            &lineas,
            &reglas,
            &[
                regla_v(100.0, 118.0, 140.0),
                regla_v(250.0, 118.0, 140.0),
                regla_v(200.0, 90.0, 150.0),
            ],
        );
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        assert!(texto_tabla(tabs[0]).contains("SISTEMA"));
        assert!(texto_tabla(tabs[0]).contains("1er"));
    }

    // ---- WD divisoria interna ----

    /// Encabezado de 3 renglones a paso 5 pt, nivel ancho a y=113 y
    /// datos a paso 17-18 pt. El hueco entre ambos (18 pt) supera el
    /// límite (1,8×5=9 pt): sin divisoria, la región se partiría.
    /// El encabezado lleva TRES segmentos por renglón: con solo dos,
    /// la excepción de bloque de dos columnas (firmas) del corte por
    /// hueco tragaría el corte y la guarda de divisoria no se podría
    /// observar (`canal_dos_columnas` exige 2 segmentos por renglón).
    /// La tercera columna desactiva esa excepción sin tocar la
    /// geometría del hueco ni del nivel.
    fn pagina_divisoria(tam_dato: f32) -> (Vec<Linea>, Vec<ReglaHorizontal>) {
        let fila3 = |izq: &str, der: &str, y: f32| {
            linea(
                vec![
                    frag(izq, 100.0, y, 10.0, 60.0),
                    frag(der, 300.0, y, 10.0, 60.0),
                    frag("N", 500.0, y, 10.0, 10.0),
                ],
                y,
                10.0,
            )
        };
        let lineas = vec![
            fila3("CAMPO", "FORMATIVO", 100.0),
            fila3("LENGUAJE", "ORAL", 105.0),
            fila3("SABERES", "CIENTIFICO", 110.0),
            linea(
                vec![
                    frag("DATO1", 100.0, 128.0, tam_dato, 40.0),
                    frag("9.0", 300.0, 128.0, tam_dato, 20.0),
                ],
                128.0,
                tam_dato,
            ),
            ancla("DATO2", "8.0", 145.0),
        ];
        let reglas = vec![regla_h(113.0, 90.0, 400.0)];
        (lineas, reglas)
    }

    #[test]
    fn wd_divisoria_interna_suprime_el_corte_por_hueco() {
        // (v0.47, WD, divisoria interna) Un nivel ancho entre dos
        // bases cuya rejilla vertical continúa por debajo (un lado
        // empieza en él o lo cruza y se extiende ≥15 pt hacia abajo)
        // es la divisoria encabezado/datos de la MISMA tabla: los
        // cortes por hueco y por línea de un solo segmento no se
        // aplican ahí.
        let (lineas, reglas) = pagina_divisoria(10.0);
        let bloques = reconstruir(&lineas, &reglas, &[regla_v(200.0, 100.0, 140.0)]);
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        assert!(texto_tabla(tabs[0]).contains("DATO1"));
        assert!(texto_tabla(tabs[0]).contains("CAMPO"));
    }

    #[test]
    fn wd_divisoria_lado_en_el_borde_no_vale() {
        // (v0.47, WD, guardas de divisoria interior) El lado que
        // continúa tiene que caer ESTRICTAMENTE DENTRO del vano del
        // nivel (no en sus bordes): un lado en el borde (x=90, borde
        // del nivel [90,400]) no es una divisoria interior y el corte
        // por hueco sí se aplica: encabezado y datos quedan en
        // bloques distintos. El fragmento de encabezado solo (una
        // fila lógica sin datos) no forma tabla y sale como
        // párrafos; la prueba exige la separación, no dos tablas:
        // la tabla de datos no traga el encabezado.
        let (lineas, reglas) = pagina_divisoria(10.0);
        let bloques = reconstruir(&lineas, &reglas, &[regla_v(90.0, 100.0, 140.0)]);
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        assert!(!texto_tabla(tabs[0]).contains("CAMPO"));
        assert!(texto_tabla(tabs[0]).contains("DATO1"));
        assert!(
            texto_parrafos(&bloques).iter().any(|t| t.contains("CAMPO")),
            "el encabezado sale como párrafos: bloques={:?}",
            bloques
        );
    }

    #[test]
    fn wd_divisoria_renglon_de_cuerpo_mayor_no_vale() {
        // (v0.47, WD, guardas de divisoria de cuerpo) La divisoria
        // solo vale si el renglón que sigue es del mismo cuerpo que
        // la tabla (no mayor que el mayor de la región + 1 pt): un
        // renglón a 12 pt tras una tabla a 10 pt no es una fila más
        // y el corte por hueco sí se aplica (misma separación que
        // el caso del lado en el borde: el encabezado sale como
        // párrafos y la tabla de datos no lo traga).
        let (lineas, reglas) = pagina_divisoria(12.0);
        let bloques = reconstruir(&lineas, &reglas, &[regla_v(200.0, 100.0, 140.0)]);
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        assert!(!texto_tabla(tabs[0]).contains("CAMPO"));
        assert!(texto_tabla(tabs[0]).contains("DATO1"));
        assert!(
            texto_parrafos(&bloques).iter().any(|t| t.contains("CAMPO")),
            "el encabezado sale como párrafos: bloques={:?}",
            bloques
        );
    }

    // ---- WD vano de anclas estrechado ----

    /// Dos anclas, un renglón de un solo segmento y un ancla más.
    fn pagina_vano(renglon: Linea) -> Vec<Linea> {
        vec![
            ancla("CAMPO", "VALOR", 100.0),
            ancla("LENGUAJE", "ORAL", 112.0),
            renglon,
            ancla("DATO", "9.0", 136.0),
        ]
    }

    #[test]
    fn wd_vano_de_anclas_admite_renglon_estrecho_de_un_segmento() {
        // (v0.47, WD, vano de anclas) Un renglón de un solo segmento
        // y estrecho (40 pt) que cae dentro del vano de las anclas
        // pertenece a la región aunque su columna no exista en las
        // columnas de página.
        let lineas = pagina_vano(linea(
            vec![frag("3er", 150.0, 124.0, 10.0, 40.0)],
            124.0,
            10.0,
        ));
        let bloques = reconstruir(&lineas, &[], &[]);
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        assert!(texto_tabla(tabs[0]).contains("3er"));
    }

    #[test]
    fn wd_vano_de_anclas_rechaza_renglon_ancho() {
        // (v0.47, WD, vano de anclas, guarda) Un renglón de un solo
        // segmento pero ANCHO (100 pt) no entra por el vano: la
        // región se corta ahí.
        let lineas = pagina_vano(linea(
            vec![frag("OBSERVACIONES", 150.0, 124.0, 10.0, 100.0)],
            124.0,
            10.0,
        ));
        let bloques = reconstruir(&lineas, &[], &[]);
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        assert!(!texto_tabla(tabs[0]).contains("OBSERVACIONES"));
    }

    #[test]
    fn wd_vano_de_anclas_renglon_de_dos_segmentos_entra_por_sus_columnas() {
        // (v0.47, WD, vano de anclas) Un renglón de dos segmentos NO
        // llega a la rama del vano: es ancla (≥2 segmentos) y sus
        // propios inicios crean columnas de página, así que el chequeo
        // por columna lo admite antes de evaluar el vano. La condición
        // «exactamente 1 segmento» de la rama del vano solo es
        // observable en renglones de un segmento (los casos estrecho /
        // ancho / fuera del vano de arriba); aquí el renglón entra
        // como fila más de la misma tabla.
        let lineas = pagina_vano(linea(
            vec![
                frag("XX", 150.0, 124.0, 10.0, 20.0),
                frag("YY", 350.0, 124.0, 10.0, 20.0),
            ],
            124.0,
            10.0,
        ));
        let bloques = reconstruir(&lineas, &[], &[]);
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        assert!(texto_tabla(tabs[0]).contains("XX"));
        assert!(texto_tabla(tabs[0]).contains("YY"));
        assert!(texto_tabla(tabs[0]).contains("DATO"));
    }

    #[test]
    fn wd_vano_de_anclas_rechaza_renglon_fuera_del_vano() {
        // (v0.47, WD, vano de anclas, guarda) Un renglón estrecho de
        // un segmento pero FUERA del vano de las anclas (x=500, vano
        // 100..360) no pertenece a la región: se corta ahí.
        let lineas = pagina_vano(linea(
            vec![frag("3er", 500.0, 124.0, 10.0, 40.0)],
            124.0,
            10.0,
        ));
        let bloques = reconstruir(&lineas, &[], &[]);
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        assert!(!texto_tabla(tabs[0]).contains("3er"));
    }

    // ---- WD corte por línea de un solo segmento ----

    /// Tres anclas a paso 11 pt y un renglón suelto a y=138
    /// (hueco 16: mayor que 1,3×11=14,3 pero menor que el límite de
    /// hueco 1,8×11=19,8, para aislar el corte 1-seg del corte por
    /// hueco; el paso 11 supera además el umbral de fila 10,8 de
    /// `region_a_tabla`, para que las anclas sean filas distintas).
    fn pagina_un_seg(renglon: Linea) -> Vec<Linea> {
        vec![
            ancla("CAMPO", "VALOR", 100.0),
            ancla("LENGUAJE", "ORAL", 111.0),
            ancla("SABERES", "CIENTIFICO", 122.0),
            renglon,
        ]
    }

    #[test]
    fn wd_corte_1seg_renglon_estrecho_tras_hueco_mayor_que_el_paso() {
        // (v0.47, WD, corte 1-seg) Una línea de un solo segmento
        // tras un hueco mayor que el paso (16 > 1,3×11) se corta si
        // es estrecha (≤80 pt): es un párrafo suelto, no una fila.
        let lineas = pagina_un_seg(linea(
            vec![frag("Fecha", 100.0, 138.0, 10.0, 50.0)],
            138.0,
            10.0,
        ));
        let bloques = reconstruir(&lineas, &[], &[]);
        assert_eq!(tablas(&bloques).len(), 1, "bloques={:?}", bloques);
        assert!(
            texto_parrafos(&bloques).iter().any(|t| t.contains("Fecha")),
            "la fecha sale como párrafo: bloques={:?}",
            bloques
        );
    }

    #[test]
    fn wd_corte_1seg_renglon_ancho_en_columna_si_se_corta() {
        // (v0.47, WD, corte 1-seg) Un renglón ancho (122 pt) que CAE
        // EN una columna que la región ya usa también se corta tras
        // un hueco mayor que el paso.
        let lineas = pagina_un_seg(linea(
            vec![frag("supernovas", 100.0, 138.0, 10.0, 122.0)],
            138.0,
            10.0,
        ));
        let bloques = reconstruir(&lineas, &[], &[]);
        assert_eq!(tablas(&bloques).len(), 1, "bloques={:?}", bloques);
        assert!(
            texto_parrafos(&bloques)
                .iter()
                .any(|t| t.contains("supernovas")),
            "el resto sale como párrafo: bloques={:?}",
            bloques
        );
    }

    #[test]
    fn wd_corte_1seg_renglon_ancho_fuera_de_columna_no_se_corta() {
        // (v0.47, WD, corte 1-seg, guarda) Un renglón ancho (120 pt)
        // que NO cae en una columna de la región (su inicio, 96, está
        // a 4 pt de la columna 100) no se corta por 1-seg: es el
        // título del bloque, no un párrafo suelto.
        let lineas = pagina_un_seg(linea(
            vec![
                frag("AAAA", 96.0, 138.0, 10.0, 30.0),
                frag("BBBB", 130.0, 138.0, 10.0, 86.0),
            ],
            138.0,
            10.0,
        ));
        let bloques = reconstruir(&lineas, &[], &[]);
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        assert!(texto_tabla(tabs[0]).contains("AAAA"));
    }

    #[test]
    fn wd_corte_1seg_con_menos_de_dos_huecos_no_se_corta() {
        // (v0.47, WD, corte 1-seg, guarda) El corte exige ≥2 huecos
        // vistos: con una sola muestra de paso (una región de dos
        // anclas) el renglón estrecho tras un hueco mayor no se
        // corta.
        let lineas = vec![
            ancla("CAMPO", "VALOR", 100.0),
            ancla("LENGUAJE", "ORAL", 111.0),
            linea(vec![frag("Fecha", 100.0, 127.0, 10.0, 50.0)], 127.0, 10.0),
        ];
        let bloques = reconstruir(&lineas, &[], &[]);
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        assert!(texto_tabla(tabs[0]).contains("Fecha"));
    }

    #[test]
    fn r16b_encabezado_tras_hueco_grande_se_queda_en_la_tabla() {
        // (v0.61, R16b) Encabezado de tabla tras un hueco grande:
        // las líneas del encabezado van a 6,6 pt con paso interno
        // 3,9-4,0; su última línea («Single-Task Eval Benchmark»)
        // queda a 13,8 pt, por encima del límite 7,1 que sale del
        // paso interno, pero le sigue un ancla en las mismas
        // columnas: es el encabezado de la misma tabla (OmniDocBench
        // Table 1), no un cambio de párrafo.
        let lineas = vec![
            linea(
                vec![
                    frag("Document", 203.0, 100.0, 6.6, 60.0),
                    frag("Type", 300.0, 100.0, 6.6, 60.0),
                ],
                100.0,
                6.6,
            ),
            linea(
                vec![frag("Benchmark", 88.8, 104.0, 6.6, 50.0)],
                104.0,
                6.6,
            ),
            linea(
                vec![
                    frag("Domain", 206.0, 108.0, 6.6, 60.0),
                    frag("BBox", 300.0, 108.0, 6.6, 60.0),
                ],
                108.0,
                6.6,
            ),
            linea(
                vec![frag(
                    "Single-Task Eval Benchmark",
                    88.8,
                    122.0,
                    6.6,
                    79.0,
                )],
                122.0,
                6.6,
            ),
            linea(
                vec![
                    frag("Robust Reading", 88.8, 135.0, 6.6, 90.0),
                    frag("1", 300.0, 135.0, 6.6, 20.0),
                ],
                135.0,
                6.6,
            ),
            linea(
                vec![
                    frag("PubLayNet", 88.8, 148.0, 6.6, 90.0),
                    frag("1", 300.0, 148.0, 6.6, 20.0),
                ],
                148.0,
                6.6,
            ),
        ];
        let bloques = reconstruir(&lineas, &[], &[]);
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        let t = texto_tabla(tabs[0]);
        assert!(
            t.contains("Single-Task Eval Benchmark"),
            "encabezado dentro de la tabla: {}",
            t
        );
        assert!(t.contains("Robust Reading"), "datos en la tabla: {}", t);
        assert!(
            !texto_parrafos(&bloques)
                .iter()
                .any(|p| p.contains("Single-Task")),
            "el encabezado no sale como párrafo: bloques={:?}",
            bloques
        );
    }

    #[test]
    fn r16b_renglon_suelto_tras_tabla_sin_ancla_detras_si_se_corta() {
        // (v0.61, R16b, guarda) El renglón suelto tras una tabla
        // también empieza en una columna de la región y al mismo
        // tamaño, pero tras él viene cuerpo, no un ancla en las
        // columnas: el corte por hueco se mantiene.
        let lineas = vec![
            ancla("CAMPO", "VALOR", 100.0),
            ancla("LENGUAJE", "ORAL", 112.0),
            ancla("SABERES", "CIENTIFICO", 124.0),
            linea(
                vec![frag("Fecha", 100.0, 148.0, 10.0, 50.0)],
                148.0,
                10.0,
            ),
            linea(
                vec![frag("Cuerpo de texto corrido", 100.0, 160.0, 10.0, 200.0)],
                160.0,
                10.0,
            ),
        ];
        let bloques = reconstruir(&lineas, &[], &[]);
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        assert!(
            !texto_tabla(tabs[0]).contains("Fecha"),
            "la fecha no entra en la tabla"
        );
        assert!(
            texto_parrafos(&bloques)
                .iter()
                .any(|t| t.contains("Fecha")),
            "la fecha sale como párrafo: bloques={:?}",
            bloques
        );
    }

    // ---- WD doble borde (regla vecina del Fix A) ----

    #[test]
    fn wd_doble_borde_entre_dos_tablas_parte_la_region() {
        // (v0.47, WD, doble borde) Dos niveles anchos entre dos
        // renglones, el de arriba cerrando un marco (un lado termina
        // en él) y el de abajo abriendo otro (un lado empieza en él),
        // son el borde inferior de una tabla y el superior de la
        // siguiente: la región se parte ahí.
        let lineas = vec![
            ancla("CAMPO", "VALOR", 100.0),
            ancla("LENGUAJE", "ORAL", 112.0),
            ancla("1er", "9.5", 130.0),
            ancla("2do", "8.0", 142.0),
        ];
        let reglas = vec![
            regla_h(116.0, 90.0, 400.0),
            regla_h(120.0, 90.0, 400.0),
        ];
        let reglas_v = vec![
            regla_v(150.0, 100.0, 116.0),
            regla_v(150.0, 120.0, 140.0),
        ];
        let bloques = reconstruir(&lineas, &reglas, &reglas_v);
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 2, "bloques={:?}", bloques);
        assert!(texto_tabla(tabs[0]).contains("CAMPO"));
        assert!(!texto_tabla(tabs[0]).contains("1er"));
        assert!(texto_tabla(tabs[1]).contains("1er"));
    }

    #[test]
    fn wd_doble_borde_sin_cierre_de_marco_no_parte() {
        // (v0.47, WD, doble borde, guarda) Dos niveles anchos no
        // parten si el de arriba no es el borde INFERIOR de un marco
        // (ningún lado termina en él): una línea suelta dentro del
        // encabezado no es borde de tabla.
        let lineas = vec![
            ancla("CAMPO", "VALOR", 100.0),
            ancla("LENGUAJE", "ORAL", 112.0),
            ancla("1er", "9.5", 130.0),
            ancla("2do", "8.0", 142.0),
        ];
        let reglas = vec![
            regla_h(116.0, 90.0, 400.0),
            regla_h(120.0, 90.0, 400.0),
        ];
        // Lado corto (10 pt): no es borde superior de marco (el
        // Fix A exige ≥15 pt), así que solo queda el doble borde,
        // que tampoco parte porque el nivel de arriba no cierra.
        let reglas_v = vec![regla_v(150.0, 120.0, 130.0)];
        let bloques = reconstruir(&lineas, &reglas, &reglas_v);
        let tabs = tablas(&bloques);
        assert_eq!(tabs.len(), 1, "bloques={:?}", bloques);
        assert!(texto_tabla(tabs[0]).contains("CAMPO"));
        assert!(texto_tabla(tabs[0]).contains("1er"));
    }
}

#[cfg(test)]
mod pruebas_continuacion_columnas {
    use super::*;
    use crate::pdf_entrada::PaginaExtraida;

    fn frag(texto: &str, x: f32, y: f32, ancho: f32) -> Fragmento {
        Fragmento {
            texto: texto.to_string(),
            x,
            y,
            tamano: 9.0,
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
            cropbox: None,
            cropbox_descartado: None,
            cropbox_descartado_por_figura: false,
            rotacion: 0,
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

    #[test]
    fn r55_refs_ultima_pagina_solo_izquierda_sigue_en_columnas() {
        // (v0.70, R55) Página 1: referencias a dos columnas.
        // Página 2: solo la columna izquierda (la derecha vacía).
        // La segunda página debe salir dentro de una sección a dos
        // columnas, no a una columna a todo lo ancho.
        let mut p1: Vec<Fragmento> = Vec::new();
        for i in 0..8 {
            let y = 100.0 + i as f32 * 22.0;
            p1.push(frag(&format!("[{}]Autor Izq {}. Titulo de la obra citada", i * 2 + 1, i), 58.0, y, 232.0));
            p1.push(frag("continuacion de la referencia citada", 78.0, y + 11.0, 212.0));
            p1.push(frag(&format!("[{}]Autor Der {}. Titulo de la obra citada", i * 2 + 2, i), 317.0, y, 232.0));
            p1.push(frag("continuacion de la referencia citada", 337.0, y + 11.0, 212.0));
        }
        let mut p2: Vec<Fragmento> = Vec::new();
        for i in 0..8 {
            let y = 100.0 + i as f32 * 22.0;
            // Tres fragmentos por renglón, como el PDF real.
            p2.push(frag(&format!("[{}]Autor Final {}", 52 + i, i), 58.0, y, 80.0));
            p2.push(frag("Titulo de la obra", 140.0, y, 80.0));
            p2.push(frag("citada aqui", 222.0, y, 68.0));
            p2.push(frag("continuacion de la", 78.0, y + 11.0, 80.0));
            p2.push(frag("referencia citada", 160.0, y + 11.0, 80.0));
            p2.push(frag("en el texto", 242.0, y + 11.0, 48.0));
        }
        // Página 3 a todo lo ancho: tras ella el cierre num=1 de la
        // continuación debe existir en el modelo.
        let p3 = vec![
            frag("Material suplementario con texto a todo lo ancho de la pagina", 58.0, 100.0, 496.0),
            frag("que sigue en una sola columna como el resto del apendice", 58.0, 114.0, 496.0),
            frag("con mas lineas de texto corrido para cerrar el documento", 58.0, 128.0, 496.0),
        ];
        let paginas = vec![pagina(1, p1), pagina(2, p2), pagina(3, p3)];
        let config = Config::default();
        let (doc, _rep) = reconstruir(&paginas, &[], &[], &[], &config);
        // El párrafo [52] vive entre un CambioColumnas num=2 y el
        // cierre num=1 que lo sigue.
        let pos52 = doc
            .bloques
            .iter()
            .position(|b| match b {
                Bloque::Parrafo { corridas, .. } => corridas
                    .iter()
                    .any(|c| c.texto.contains("[52]")),
                _ => false,
            })
            .expect("debe existir el párrafo [52]");
        let abre = doc.bloques[..pos52].iter().rposition(|b| {
            matches!(b, Bloque::CambioColumnas { num, .. } if *num >= 2)
        });
        let cierra = doc.bloques[pos52..].iter().position(|b| {
            matches!(b, Bloque::CambioColumnas { num, .. } if *num == 1)
        });
        assert!(abre.is_some(), "sin apertura de columnas antes de [52]: {:?}", doc.bloques.len());
        assert!(cierra.is_some(), "sin cierre de columnas tras [52]: {:?}", doc.bloques.iter().map(|b| match b {
            Bloque::CambioColumnas { num, .. } => format!("cols{}", num),
            Bloque::Parrafo { corridas, .. } => corridas.iter().map(|c| c.texto.as_str()).collect::<String>().chars().take(18).collect(),
            _ => "otro".to_string(),
        }).collect::<Vec<_>>());
        // Y entre la apertura y [52] no hay un cierre num=1 (si lo
        // hubiera, [52] estaría fuera de la sección).
        let abre = abre.unwrap();
        assert!(
            !doc.bloques[abre..pos52]
                .iter()
                .any(|b| matches!(b, Bloque::CambioColumnas { num, .. } if *num == 1)),
            "cierre de columnas entre la apertura y [52]"
        );
    }
}
