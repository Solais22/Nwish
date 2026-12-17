//! Reconstruccion orden (v0.41, punto 5).
//!
//! Código movido sin cambios desde src/reconstruccion.rs; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use crate::lineas::{Corrida, Linea, agrupar_lineas, hueco_entre, racimos, segmentos_de_linea, texto_linea};
use crate::documento_logico::{Bloque, ParrafoTexto};
use crate::pdf_entrada::{Fragmento, ReglaHorizontal, ReglaVertical};
use crate::config::Config;
use crate::reconstruccion_parrafos::{lineas_a_parrafos, tamano_cuerpo_pagina};
use crate::reconstruccion_listas::{EstadoListas, marcador_de_linea};
use crate::reconstruccion_tablas::{DestinoRegion, region_a_tabla};

/// Detecta una banda vertical vacía (sin texto) que separa dos columnas.
/// Devuelve (x0, x1) de la banda si hay texto a ambos lados.
pub(crate) fn detectar_banda_columnas(fragmentos: &[Fragmento]) -> Option<(f32, f32)> {
    if fragmentos.len() < 6 {
        return None;
    }
    let mut bordes: Vec<f32> = Vec::new();
    for f in fragmentos {
        bordes.push(f.x);
        bordes.push(f.x + f.ancho);
    }
    bordes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    bordes.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    let mut mejor: Option<(f32, f32)> = None;
    for w in bordes.windows(2) {
        let (a, b) = (w[0], w[1]);
        if b - a < 40.0 {
            continue;
        }
        // ¿Algún fragmento cruza la banda?
        let cruza = fragmentos
            .iter()
            .any(|f| f.x < b && f.x + f.ancho > a);
        if cruza {
            continue;
        }
        let mut ys_izq: Vec<f32> = Vec::new();
        let mut ys_der: Vec<f32> = Vec::new();
        for f in fragmentos {
            if f.x + f.ancho <= a {
                ys_izq.push((f.y * 10.0).round() / 10.0);
            } else if f.x >= b {
                ys_der.push((f.y * 10.0).round() / 10.0);
            }
        }
        ys_izq.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
        ys_izq.dedup();
        ys_der.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
        ys_der.dedup();
        if ys_izq.len() < 4 || ys_der.len() < 4 {
            continue;
        }
        // En una tabla, las celdas de ambos lados comparten las mismas y
        // (las filas); en dos columnas de texto, las líneas fluyen por
        // separado y casi no coinciden. Si coinciden mucho, no son columnas.
        // (v0.31) El umbral es 0.5, no 0.4: una figura junto al texto
        // comparte algunas bases por coincidencia (la Figura 20.3 del
        // Cosmos mide 0.42: sus dos filas de etiquetas caen a la altura
        // de renglones del cuerpo) y no por eso es una tabla; una tabla
        // real comparte casi todas sus filas (0.8-1.0). Con 0.4, quitar
        // el folio (un número solo al pie, que no es texto) bastaba para
        // que la banda se rechazara y la tabla se perdiera.
        let compartidas = ys_izq
            .iter()
            .filter(|y| ys_der.iter().any(|z| (*y - *z).abs() <= 2.5))
            .count();
        let menor = ys_izq.len().min(ys_der.len()) as f32;
        if compartidas as f32 / menor > 0.5 {
            continue;
        }
        let ancho_banda = b - a;
        let es_mejor = match mejor {
            Some((a0, b0)) => ancho_banda > b0 - a0,
            None => true,
        };
        if es_mejor {
            mejor = Some((a, b));
        }
    }
    mejor
}

/// Grupo de fragmentos de una misma columna (o de ancho completo).
pub(crate) struct GrupoColumna {
    pub(crate) fragmentos: Vec<Fragmento>,
    pub(crate) x0: f32,
    pub(crate) x1: f32,
}

/// Divide los fragmentos del cuerpo en grupos de lectura: título de ancho
/// completo arriba, columna izquierda, columna derecha, resto abajo.
pub(crate) fn dividir_columnas(fragmentos: &[Fragmento], ancho_pagina: f32) -> Vec<GrupoColumna> {
    let unico = vec![GrupoColumna {
        fragmentos: fragmentos.to_vec(),
        x0: 0.0,
        x1: ancho_pagina,
    }];
    let (b0, b1) = match detectar_banda_columnas(fragmentos) {
        Some(b) => b,
        None => return unico,
    };
    let mut izquierda: Vec<Fragmento> = Vec::new();
    let mut derecha: Vec<Fragmento> = Vec::new();
    let mut completos: Vec<Fragmento> = Vec::new();
    for f in fragmentos {
        if f.x + f.ancho <= b0 {
            izquierda.push(f.clone());
        } else if f.x >= b1 {
            derecha.push(f.clone());
        } else {
            completos.push(f.clone());
        }
    }
    if izquierda.is_empty() || derecha.is_empty() {
        return unico;
    }
    // y de inicio y fin del texto de las columnas.
    let y_min_col = izquierda
        .iter()
        .chain(derecha.iter())
        .map(|f| f.y)
        .fold(f32::INFINITY, f32::min);
    let mut arriba: Vec<Fragmento> = Vec::new();
    let mut abajo: Vec<Fragmento> = Vec::new();
    for f in completos {
        if f.y <= y_min_col + 2.0 {
            arriba.push(f);
        } else {
            abajo.push(f);
        }
    }
    let x_max_izq = izquierda
        .iter()
        .map(|f| f.x + f.ancho)
        .fold(0.0f32, f32::max);
    let x_min_der = derecha.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
    let mut grupos: Vec<GrupoColumna> = Vec::new();
    if !arriba.is_empty() {
        grupos.push(GrupoColumna {
            fragmentos: arriba,
            x0: 0.0,
            x1: ancho_pagina,
        });
    }
    grupos.push(GrupoColumna {
        fragmentos: izquierda,
        x0: 0.0,
        x1: x_max_izq,
    });
    grupos.push(GrupoColumna {
        fragmentos: derecha,
        x0: x_min_der,
        x1: ancho_pagina,
    });
    if !abajo.is_empty() {
        grupos.push(GrupoColumna {
            fragmentos: abajo,
            x0: 0.0,
            x1: ancho_pagina,
        });
    }
    grupos
}

/// Tabla con bordes en una página girada (/Rotate 90/270, v0.23).
///
/// Todo el texto de una página girada queda vertical en el espacio de
/// visualización y `reconstruir` lo aparta a `rotados`, así que nunca
/// llega al detector de tablas: en tabla-girada.pdf la página girada se
/// degradaba a párrafos (límite diagnosticado en v0.19, donde se creía
/// que el fallo estaba en `region_a_tabla`; en realidad los fragmentos
/// ni siquiera llegaban ahí).
///
/// Sonda conservadora: se traspone la geometría al espacio del autor
/// (sin /Rotate, y desde arriba) y se prueba el detector normal sobre
/// ella, con las reglas también traspuestas. Con bordes (v0.23) solo se
/// acepta si hay bordes dibujados que crucen la caja del texto (al
/// menos una regla horizontal y una vertical) y ninguna línea empieza
/// con marcador de lista: sin bordes, una prosa o una lista girada
/// podrían parecer una tabla. Sin bordes (v0.24) se intenta el camino
/// sin bordes (filas por hueco vertical) con una guarda de flujo extra
/// (al menos dos columnas con texto en el 40% de las filas): la tabla
/// sale sin rejilla dibujada. La sonda recibe TODOS los rotados como
/// una sola región y `region_a_tabla` consume todas sus líneas cuando
/// devuelve una tabla, así que la tabla aceptada contiene todos los
/// fragmentos; si no se acepta, no cambia nada y los rotados salen como
/// párrafos, como antes. Los rellenos/degradados no se trasponen (se
/// pasan vacíos): la tabla puede perder el sombreado de celda, pero no
/// su estructura.
pub(crate) fn tabla_en_rotados(
    rotados: &[Fragmento],
    pagina: &crate::pdf_entrada::PaginaExtraida,
    config: &Config,
) -> Option<Bloque> {
    let rot = pagina.rotacion;
    if rot != 90 && rot != 270 {
        return None;
    }
    if rotados.len() < 4 {
        return None;
    }
    let (w, h) = (pagina.ancho_pt, pagina.alto_pt);
    // Trasposición al espacio del autor (y desde arriba). En 90° es
    // (x, y) -> (y, H - x); en 270° es (x, y) -> (W - y, x). El largo
    // de la cadena y el tamaño no cambian: solo gira la posición.
    let mut transpuestos: Vec<Fragmento> = Vec::with_capacity(rotados.len());
    for f in rotados {
        let (x, y) = if rot == 90 {
            (f.y, h - f.x)
        } else {
            (w - f.y, f.x)
        };
        let mut g = f.clone();
        g.x = x;
        g.y = y;
        g.angulo = 0.0;
        transpuestos.push(g);
    }
    // Reglas traspuestas al mismo espacio.
    let mut reglas: Vec<ReglaHorizontal> = Vec::new();
    let mut reglas_v: Vec<ReglaVertical> = Vec::new();
    if rot == 90 {
        for r in &pagina.reglas_horizontales {
            reglas_v.push(ReglaVertical {
                x: r.y,
                y0: h - r.x1,
                y1: h - r.x0,
             color: r.color, grosor_pt: r.grosor_pt });
        }
        for r in &pagina.reglas_verticales {
            reglas.push(ReglaHorizontal {
                y: h - r.x,
                x0: r.y0,
                x1: r.y1,
             color: r.color, grosor_pt: r.grosor_pt });
        }
    } else {
        for r in &pagina.reglas_horizontales {
            reglas_v.push(ReglaVertical {
                x: w - r.y,
                y0: r.x0,
                y1: r.x1,
             color: r.color, grosor_pt: r.grosor_pt });
        }
        for r in &pagina.reglas_verticales {
            reglas.push(ReglaHorizontal {
                y: r.x,
                x0: w - r.y1,
                x1: w - r.y0,
             color: r.color, grosor_pt: r.grosor_pt });
        }
    }
    // Guarda de bordes: al menos una regla horizontal y una vertical
    // que crucen la caja del texto traspuesto.
    let x0 = transpuestos
        .iter()
        .map(|f| f.x)
        .fold(f32::INFINITY, f32::min);
    let x1 = transpuestos
        .iter()
        .map(|f| f.x + f.ancho)
        .fold(0.0f32, f32::max);
    let y0 = transpuestos
        .iter()
        .map(|f| f.y)
        .fold(f32::INFINITY, f32::min);
    let y1 = transpuestos
        .iter()
        .map(|f| f.y + f.tamano)
        .fold(0.0f32, f32::max);
    let hay_h = reglas
        .iter()
        .any(|r| r.y >= y0 - 2.0 && r.y <= y1 + 2.0 && r.x0 <= x1 && r.x1 >= x0);
    let hay_v = reglas_v
        .iter()
        .any(|r| r.x >= x0 - 2.0 && r.x <= x1 + 2.0 && r.y0 <= y1 && r.y1 >= y0);
    // Con bordes (v0.23) o sin ellos (v0.24): sin bordes no se rechaza,
    // se intenta el camino sin bordes (filas por hueco vertical, como
    // en el flujo normal desde v0.6) con una guarda de flujo extra —
    // ver el brazo Tabla.
    let con_bordes = hay_h && hay_v;
    // Líneas en el espacio traspuesto (el filtro de pie se desactiva:
    // los rotados ya pasaron el filtro de pie en espacio de
    // visualización).
    let lineas = agrupar_lineas(&transpuestos, h + 100.0);
    if lineas.len() < 2 {
        return None;
    }
    // Ninguna línea con marcador de lista: una lista girada parece
    // una tabla de dos columnas.
    if lineas.iter().any(|l| marcador_de_linea(l, config).is_some()) {
        return None;
    }
    // Columnas globales, igual que en el flujo normal.
    let mut inicios_columna: Vec<f32> = Vec::new();
    for linea in &lineas {
        let segs = segmentos_de_linea(linea, config.hueco_segmento_min_pt);
        if segs.len() >= 2 && marcador_de_linea(linea, config).is_none() {
            for (x, _) in &segs {
                inicios_columna.push(*x);
            }
        }
    }
    let columnas = racimos(inicios_columna, 5.0);
    let mut muestras: Vec<(f32, f32)> = Vec::new();
    // Sin bordes se pasan las reglas vacías: region_a_tabla parte las
    // filas por hueco vertical (camino v0.1) y marca con_bordes=false,
    // así que la tabla sale sin rejilla dibujada.
    let reglas_tabla: &[ReglaHorizontal] = if con_bordes { &reglas } else { &[] };
    let reglas_v_tabla: &[ReglaVertical] = if con_bordes { &reglas_v } else { &[] };
    match region_a_tabla(
        &lineas, &columnas, w, reglas_tabla, reglas_v_tabla, &[], &[], None, &mut muestras,
        &[], config,
    ) {
        DestinoRegion::Tabla(tabla) => {
            // Guarda de densidad (v0.23): en una página girada, las
            // etiquetas sueltas de las esquinas (p. ej. las marcas de
            // 027-cropped-rotated-scaled, dentro de rectángulos de
            // color con borde trazado) se alinean en filas/columnas y
            // forman una tabla rala con la mayoría de las celdas
            // vacías. Una tabla real con bordes tiene casi todas las
            // celdas llenas. Se exigen al menos 2 filas y al menos
            // dos tercios de las celdas con texto; si no, la página
            // se deja como párrafos, igual que en v0.22. El umbral
            // es deliberadamente estricto: una tabla girada real
            // con bordes va casi llena, y fallar aquí solo degrada
            // a párrafos (v0.22), no rompe nada.
            if let Bloque::Tabla {
                filas, encabezado, ..
            } = &tabla
            {
                let total: usize = filas.iter().map(|f| f.len()).sum();
                let llenas = filas
                    .iter()
                    .flat_map(|f| f.iter())
                    .filter(|c| c.tiene_texto())
                    .count();
                if filas.len() >= 2 && total > 0 && llenas * 3 >= total * 2 {
                    if con_bordes {
                        return Some(tabla);
                    }
                    // Guarda de flujo (v0.24, solo sin bordes): al menos
                    // dos columnas con texto en el 40% o más de las filas
                    // (encabezado incluido). Sin ella, una página con un
                    // título centrado entre líneas de prosa pasa la
                    // densidad (3 filas x 2 columnas, 4/6 celdas llenas)
                    // y saldría como tabla. Una tabla real sin bordes
                    // tiene todas sus columnas con flujo; una columna
                    // rala es un adorno, no una columna.
                    let n_filas = filas.len() + usize::from(encabezado.is_some());
                    let n_cols = filas.first().map(|f| f.len()).unwrap_or(0);
                    let mut con_flujo = 0usize;
                    for c in 0..n_cols {
                        let mut con_texto = 0usize;
                        if let Some(enc) = encabezado {
                            if enc.get(c).map(|cel| cel.tiene_texto()).unwrap_or(false) {
                                con_texto += 1;
                            }
                        }
                        for fila in filas {
                            if fila.get(c).map(|cel| cel.tiene_texto()).unwrap_or(false) {
                                con_texto += 1;
                            }
                        }
                        if n_filas > 0 && con_texto * 5 >= n_filas * 2 {
                            con_flujo += 1;
                        }
                    }
                    if con_flujo >= 2 {
                        return Some(tabla);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// Reconstruye los fragmentos de texto girado (90°/270°) como párrafos:
/// se agrupan por su coordenada perpendicular y se ordenan en el sentido
/// de lectura. Es aproximado; se anota en el reporte.
pub(crate) fn reconstruir_rotados(
    rotados: &[Fragmento],
    estado_listas: &mut EstadoListas,
    config: &Config,
    // (v0.71, R56) Geometría lateral de la página (ancho, margen
    // izquierdo, margen derecho) cuando el texto lateral rotado
    // puede salir como cuadro girado: modo fiel y página sin
    // /Rotate. None = horizontalizar como siempre.
    lateral: Option<(f32, f32, f32)>,
) -> Vec<(Bloque, f32)> {
    let mut bloques: Vec<(Bloque, f32)> = Vec::new();
    // Texto boca abajo (v0.18, Tm 180°): corre horizontal de derecha
    // a izquierda; se agrupa por fila (y) y dentro de la fila de
    // derecha a izquierda. Sin esto se trataba como columna vertical
    // (ángulo 90) y el orden salía revuelto.
    let mut filas_180: Vec<Fragmento> = Vec::new();
    let mut resto: Vec<Fragmento> = Vec::new();
    for f in rotados {
        if (f.angulo.abs() - 180.0).abs() < 1.0 {
            filas_180.push(f.clone());
        } else {
            resto.push(f.clone());
        }
    }
    // Agrupa por ángulo (90 o 270) y por x (tolerancia 4 pt). El texto
    // en escritura vertical (WMode 1, v0.17) va en grupos propios: sus
    // columnas se leen de derecha a izquierda y dentro de cada columna
    // de arriba abajo, al revés que el texto girado con Tm.
    let mut grupos: Vec<(f32, f32, bool, Vec<Fragmento>)> = Vec::new();
    for frag in &resto {
        let angulo = if frag.angulo > 0.0 { 90.0 } else { 270.0 };
        let mut colocado = false;
        for (a, x, v, fs) in &mut grupos {
            if *a == angulo && *v == frag.vertical && (frag.x - *x).abs() <= 4.0 {
                fs.push(frag.clone());
                colocado = true;
                break;
            }
        }
        if !colocado {
            grupos.push((angulo, frag.x, frag.vertical, vec![frag.clone()]));
        }
    }
    grupos.sort_by(|a, b| {
        // Columnas verticales: de derecha a izquierda (x mayor
        // primero). Texto girado: de izquierda a derecha, como antes.
        if a.2 != b.2 {
            return b.2.cmp(&a.2);
        }
        if a.2 {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
        } else {
            a.1.partial_cmp(&b.1)
                .unwrap_or(std::cmp::Ordering::Equal)
        }
    });
    for (angulo, _, es_vertical, mut frags) in grupos {
        // Vertical (WMode 1): se lee de arriba abajo (y creciente en
        // coords. de arriba). 90°: se lee de abajo arriba (y
        // decreciente). 270°: se lee de arriba abajo (y creciente).
        if es_vertical || angulo != 90.0 {
            frags.sort_by(|a, b| {
                a.y.partial_cmp(&b.y)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        } else {
            frags.sort_by(|a, b| {
                b.y.partial_cmp(&a.y)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        // (v0.71, R56) Caja medida del grupo antes de consumir los
        // fragmentos: base x, tamaño, y extremos en y según el
        // sentido de lectura (90° lee de abajo arriba: cada fragmento
        // arranca en su y y corre hacia arriba su ancho; 270° al
        // revés).
        let geo_grupo = {
            let x_base = frags.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
            let tam = frags.iter().map(|f| f.tamano).fold(0.0f32, f32::max);
            // (v0.94, R146) El ancho del fragmento es su largo
            // medido en la dirección de lectura (el intérprete ya
            // no lo reduce a la extensión en x); solo si no viene
            // medido se estima por caracteres × tamaño × 0,46.
            let largo_est = |f: &Fragmento| {
                if f.ancho > 1.0 {
                    f.ancho
                } else {
                    f.texto.chars().count() as f32 * f.tamano * 0.46
                }
            };
            let (y_top, y_bot) = if angulo == 90.0 {
                let ultimo = frags
                    .iter()
                    .min_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal));
                (
                    ultimo.map(|f| f.y - largo_est(f)).unwrap_or(0.0),
                    frags.iter().map(|f| f.y).fold(0.0f32, f32::max),
                )
            } else {
                let ultimo = frags
                    .iter()
                    .max_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal));
                (
                    frags.iter().map(|f| f.y).fold(f32::INFINITY, f32::min),
                    ultimo.map(|f| f.y + largo_est(f)).unwrap_or(0.0),
                )
            };
            (x_base, tam, y_top, y_bot)
        };
        // Un grupo es una columna (una línea sin girar): sus
        // fragmentos son palabras de esa línea, no renglones
        // apilados, así que van en una sola línea unidos por el hueco
        // en y (v0.18). Si el hueco tras un fragmento es grande
        // (>1.6× el tamaño, como el corte de párrafo), es otro
        // renglón y se parte la línea. Sin esto, dos corridas de la
        // misma línea (p. ej. el texto árabe de habibi-rotated, en
        // dos TJ) salían como párrafos distintos.
        let mut lineas: Vec<Linea> = Vec::new();
        let mut actual: Vec<Fragmento> = Vec::new();
        for f in frags {
            if let Some(prev) = actual.last() {
                if hueco_entre(prev, &f) > 1.6 * prev.tamano.max(8.0) {
                    let y0 = actual.first().map(|g| g.y).unwrap_or(0.0);
                    let x0 = actual.first().map(|g| g.x).unwrap_or(0.0);
                    let tam = actual
                        .iter()
                        .map(|g| g.tamano)
                        .fold(0.0f32, f32::max);
                    lineas.push(Linea {
                        fragmentos: std::mem::take(&mut actual),
                        x: x0,
                        y: y0,
                        tamano: tam,
                        capitular: None,
                    });
                }
            }
            actual.push(f);
        }
        if !actual.is_empty() {
            let y0 = actual.first().map(|g| g.y).unwrap_or(0.0);
            let x0 = actual.first().map(|g| g.x).unwrap_or(0.0);
            let tam = actual.iter().map(|g| g.tamano).fold(0.0f32, f32::max);
            lineas.push(Linea {
                fragmentos: actual,
                x: x0,
                y: y0,
                tamano: tam,
                        capitular: None,
            });
        }
        let y0 = lineas.first().map(|l| l.y).unwrap_or(0.0);
        // El texto girado no entra en las muestras del cuerpo (sus
        // coordenadas no son baselines normales) ni en la primera
        // información del documento.
        let mut descarte_paso: Vec<(f32, f32)> = Vec::new();
        let mut descarte_despues: Vec<(f32, f32)> = Vec::new();
        let mut descarte_lista: Vec<(f32, f32)> = Vec::new();
        let mut descarte_primera: Option<(f32, f32)> = None;
        let mut paras = lineas_a_parrafos(
            &lineas,
            estado_listas,
            &mut descarte_paso,
            &mut descarte_despues,
            &mut descarte_lista,
            &mut descarte_primera,
            None,
            // Texto girado: sin detección de centrado.
            0.0,
            1.2,
            0.0,
            &[],
            &[],
            &[],
            (0.0, 0.0, 0.0, 0.0),
            config,
            tamano_cuerpo_pagina(&lineas, true),
        );
        // (v0.71, R56; v0.94, R146) Regla general: «el texto
        // girado de un renglón no es un párrafo del flujo: es un
        // rótulo/sello y sale como cuadro anclado girado en su
        // sitio, en el margen o dentro del cuerpo». Qué pasa —
        // solo el sello lateral conservaba la rotación y el
        // rótulo girado del cuerpo (eje de figura) salía párrafo
        // horizontal; por qué — la guarda exigía la caja entera
        // fuera del cuerpo. Guardas que quedan: fiel sin /Rotate
        // (geometría dada), no escritura vertical, una sola línea
        // y ángulo de verdad ±90° (un diagonal no se fuerza a
        // 90: sigue horizontal, límite declarado). En limpio no
        // hay geometría y el girado sigue párrafo editable.
        let (x_base, tam_grupo, y_top, y_bot) = geo_grupo;
        let alto_caja = (tam_grupo * 1.1).max(6.0);
        let x_caja = if angulo == 90.0 {
            x_base - alto_caja
        } else {
            x_base
        };
        let angulo_recto = lineas.iter().all(|l| {
            l.fragmentos
                .iter()
                .all(|f| (f.angulo.abs() - 90.0).abs() <= 10.0)
        });
        let es_girado = !es_vertical && lineas.len() == 1 && angulo_recto && lateral.is_some();
        if es_girado
            && paras
                .iter()
                .all(|(b, _)| matches!(b, Bloque::Parrafo { .. }))
        {
            let parrafos: Vec<ParrafoTexto> = paras
                .drain(..)
                .filter_map(|(b, _)| match b {
                    Bloque::Parrafo {
                        corridas,
                        estilo,
                        lista,
                        centrado,
                        ..
                    } => Some(ParrafoTexto {
                        corridas,
                        estilo,
                        lista,
                        centrado,
                    }),
                    _ => None,
                })
                .collect();
            bloques.push((
                Bloque::CuadroTexto {
                    x_pt: x_caja.max(0.0),
                    y_pt: y_top.max(0.0),
                    ancho_pt: (y_bot - y_top + 4.0).max(10.0),
                    alto_pt: alto_caja,
                    parrafos,
                    borde: None,
                    relleno: None,
                    sobre_foto: false,
                    // PDF 90° lee de abajo arriba = Word 270° horario.
                    rotacion_grados: if angulo == 90.0 { 270.0 } else { 90.0 },
                    ancla_parrafo: false,
                    anclado: true,
                    espacio_antes_pt: 0.0,
                    radio_pt: 0.0,
                },
                y0,
            ));
        } else {
            for (b, _) in paras.drain(..) {
                bloques.push((b, y0));
            }
        }
    }
    // Filas boca abajo: cada fila es un renglón que se lee de derecha
    // a izquierda; las filas van de arriba abajo.
    if !filas_180.is_empty() {
        let mut filas: Vec<Vec<Fragmento>> = Vec::new();
        for f in filas_180 {
            let mut colocada = false;
            for fila in &mut filas {
                if (f.y - fila[0].y).abs() <= 2.5 {
                    fila.push(f.clone());
                    colocada = true;
                    break;
                }
            }
            if !colocada {
                filas.push(vec![f.clone()]);
            }
        }
        filas.sort_by(|a, b| {
            a[0].y.partial_cmp(&b[0].y)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut lineas: Vec<Linea> = Vec::new();
        for mut fila in filas {
            fila.sort_by(|a, b| {
                b.x.partial_cmp(&a.x)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            // Como en las columnas: los fragmentos adyacentes de la
            // fila son palabras de un renglón y van en una línea.
            let mut actual: Vec<Fragmento> = Vec::new();
            for f in fila {
                if let Some(prev) = actual.last() {
                    if hueco_entre(prev, &f) > 1.6 * prev.tamano.max(8.0) {
                        let y0 = actual.first().map(|g| g.y).unwrap_or(0.0);
                        let x0 = actual
                            .iter()
                            .map(|g| g.x)
                            .fold(f32::INFINITY, f32::min);
                        let tam = actual
                            .iter()
                            .map(|g| g.tamano)
                            .fold(0.0f32, f32::max);
                        lineas.push(Linea {
                            fragmentos: std::mem::take(&mut actual),
                            x: if x0.is_finite() { x0 } else { 0.0 },
                            y: y0,
                            tamano: tam,
                        capitular: None,
                        });
                    }
                }
                actual.push(f);
            }
            if !actual.is_empty() {
                let y0 = actual.first().map(|g| g.y).unwrap_or(0.0);
                let x0 = actual.iter().map(|g| g.x).fold(f32::INFINITY, f32::min);
                let tam = actual.iter().map(|g| g.tamano).fold(0.0f32, f32::max);
                lineas.push(Linea {
                    fragmentos: actual,
                    x: if x0.is_finite() { x0 } else { 0.0 },
                    y: y0,
                    tamano: tam,
                        capitular: None,
                });
            }
        }
        let y0 = lineas.first().map(|l| l.y).unwrap_or(0.0);
        let mut descarte_paso: Vec<(f32, f32)> = Vec::new();
        let mut descarte_despues: Vec<(f32, f32)> = Vec::new();
        let mut descarte_lista: Vec<(f32, f32)> = Vec::new();
        let mut descarte_primera: Option<(f32, f32)> = None;
        let mut paras = lineas_a_parrafos(
            &lineas,
            estado_listas,
            &mut descarte_paso,
            &mut descarte_despues,
            &mut descarte_lista,
            &mut descarte_primera,
            None,
            0.0,
            1.2,
            0.0,
            &[],
            &[],
            &[],
            (0.0, 0.0, 0.0, 0.0),
            config,
            tamano_cuerpo_pagina(&lineas, true),
        );
        for (b, _) in paras.drain(..) {
            bloques.push((b, y0));
        }
    }
    bloques
}

/// Extrae las notas al pie de los fragmentos del pie de página.
/// Devuelve (número -> corridas) en orden de aparición.
/// Notas al pie del PDF: (número, corridas, x izquierda, x derecha,
/// y base de la línea). La geometría se conserva para la alineación
/// derecha (v0.18): una nota sin referencia alineada al borde derecho
/// de una imagen (p. ej. el autor bajo la foto de portada) sale con
/// jc=right en vez de pegada al margen izquierdo.
pub(crate) fn procesar_pie(
    pie: &[Fragmento],
    alto_pagina: f32,
    config: &Config,
) -> Vec<(u32, Vec<Corrida>, f32, f32, f32)> {
    let lineas = agrupar_lineas(pie, alto_pagina + 100.0);
    let mut notas: Vec<(u32, Vec<Corrida>, f32, f32, f32)> = Vec::new();
    let mut siguiente = 1u32;
    for linea in &lineas {
        let texto = texto_linea(linea, config).trim().to_string();
        if texto.is_empty() {
            continue;
        }
        // Números de página sueltos no son notas.
        if texto.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if texto.to_lowercase().starts_with("página ") {
            continue;
        }
        // Número inicial: "1 Texto..." o "1. Texto...".
        let mut numero: Option<u32> = None;
        let mut digitos = String::new();
        for c in texto.chars() {
            if c.is_ascii_digit() && digitos.len() < 3 {
                digitos.push(c);
            } else {
                break;
            }
        }
        if !digitos.is_empty() {
            let resto = &texto[digitos.len()..];
            if resto.is_empty()
                || resto.starts_with('.')
                || resto.starts_with(')')
                || resto.starts_with(char::is_whitespace)
            {
                numero = digitos.parse().ok();
            }
        }
        let numero = match numero {
            Some(n) => n,
            None => {
                let n = siguiente;
                siguiente += 1;
                n
            }
        };
        siguiente = siguiente.max(numero + 1);
        // Quita el número inicial del texto de la nota.
        let mut linea_nota = linea.clone();
        if numero.to_string().len() <= texto.len() {
            let prefijo = numero.to_string();
            if texto.starts_with(&prefijo) {
                let mut resto = texto[prefijo.len()..].to_string();
                if resto.starts_with('.') || resto.starts_with(')') {
                    resto.remove(0);
                }
                let resto = resto.trim_start().to_string();
                if !resto.is_empty() {
                    linea_nota.fragmentos = vec![Fragmento {
                        texto: resto,
                        x: linea.x,
                        y: linea.y,
                        tamano: linea.tamano,
                        negrita: false,
                        cursiva: false,
                        ancho: 0.0,
                        color: linea.fragmentos.first().and_then(|f| f.color),
                        fuente: linea
                            .fragmentos
                            .first()
                            .map(|f| f.fuente.clone())
                            .unwrap_or_default(),
                        enlace: None,
                        enlace_interno: None,
                        angulo: 0.0,
                        vertical: false,
                        nota_pie: None,
                        subrayado: linea
                            .fragmentos
                            .first()
                            .map(|f| f.subrayado)
                            .unwrap_or(false),
                        tachado: linea
                            .fragmentos
                            .first()
                            .map(|f| f.tachado)
                            .unwrap_or(false),
                        orden: 0,
                        desplazamiento: 0.0,
                        resaltado: None,
                        mcid: linea.fragmentos.first().and_then(|f| f.mcid),
                        orden_estructura: linea
                            .fragmentos
                            .first()
                            .and_then(|f| f.orden_estructura),
                        rol_estructura: linea
                            .fragmentos
                            .first()
                            .and_then(|f| f.rol_estructura),
                        lang: linea.fragmentos.first().and_then(|f| f.lang.clone()),
                        campo_formulario: None,
                        de_ocr: false,
                        artefacto: None,
                        glifos_x: Vec::new(),
                    }];
                }
            }
        }
        let corridas = linea_nota.corridas(config);
        if !corridas.iter().all(|c| c.texto.trim().is_empty()) {
            let x0 = linea
                .fragmentos
                .iter()
                .map(|f| f.x)
                .fold(f32::INFINITY, f32::min);
            let x1 = linea
                .fragmentos
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max);
            notas.push((numero, corridas, x0, x1, linea.y));
        }
    }
    notas
}

#[cfg(test)]
mod pruebas_r56 {
    use super::*;
    use crate::reconstruccion_listas::EstadoListas;

    fn frag(x: f32, angulo: f32) -> Fragmento {
        Fragmento {
            texto: "Sello lateral de prueba".to_string(),
            x,
            y: 560.0,
            tamano: 20.0,
            negrita: false,
            cursiva: false,
            ancho: 260.0,
            color: None,
            fuente: "Times".to_string(),
            enlace: None,
            enlace_interno: None,
            angulo,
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
    fn sello_lateral_rotado_sale_como_cuadro_girado() {
        // Base x=36 (borde derecho de la caja), margen izquierdo 54:
        // la caja entera vive en el margen lateral.
        let mut estado = EstadoListas::default();
        let bloques = reconstruir_rotados(
            &[frag(36.0, 90.0)],
            &mut estado,
            &Config::default(),
            Some((612.0, 54.0, 54.0)),
        );
        assert_eq!(bloques.len(), 1);
        match &bloques[0].0 {
            Bloque::CuadroTexto {
                x_pt,
                y_pt,
                ancho_pt,
                rotacion_grados,
                anclado,
                parrafos,
                ..
            } => {
                assert!(*anclado);
                assert_eq!(*rotacion_grados, 270.0);
                assert!(*x_pt < 54.0, "x={x_pt}");
                // (v0.94, R146) Largo medido (ancho=260), no estimado
                // por caracteres: y_top = 560 - 260 = 300.
                assert!((*y_pt - 300.0).abs() < 1.0, "y={y_pt}");
                assert!(*ancho_pt > 200.0);
                assert_eq!(parrafos.len(), 1);
            }
            otro => panic!("se esperaba cuadro girado, salió {otro:?}"),
        }
    }

    #[test]
    fn r146_rotado_dentro_del_cuerpo_conserva_rotacion() {
        // (v0.94, R146) Mismo rótulo dentro del cuerpo (x=200):
        // sale cuadro girado en su sitio, no párrafo horizontal.
        let mut estado = EstadoListas::default();
        let bloques = reconstruir_rotados(
            &[frag(200.0, 90.0)],
            &mut estado,
            &Config::default(),
            Some((612.0, 54.0, 54.0)),
        );
        assert_eq!(bloques.len(), 1);
        match &bloques[0].0 {
            Bloque::CuadroTexto {
                x_pt,
                rotacion_grados,
                anclado,
                ..
            } => {
                assert!(*anclado);
                assert_eq!(*rotacion_grados, 270.0);
                assert!((*x_pt - 178.0).abs() < 1.0, "x={x_pt}");
            }
            otro => panic!("se esperaba cuadro girado, salió {otro:?}"),
        }
        // Sin geometría (limpio) sigue párrafo editable, y un
        // diagonal (45°) no se fuerza a 90°.
        let mut estado = EstadoListas::default();
        let bloques = reconstruir_rotados(
            &[frag(200.0, 90.0)],
            &mut estado,
            &Config::default(),
            None,
        );
        assert!(bloques
            .iter()
            .all(|(b, _)| matches!(b, Bloque::Parrafo { .. })));
        let mut estado = EstadoListas::default();
        let bloques = reconstruir_rotados(
            &[frag(200.0, 45.0)],
            &mut estado,
            &Config::default(),
            Some((612.0, 54.0, 54.0)),
        );
        assert!(bloques
            .iter()
            .all(|(b, _)| matches!(b, Bloque::Parrafo { .. })));
    }
}
