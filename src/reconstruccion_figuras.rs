//! Reconstruccion figuras (v0.41, punto 5).
//!
//! Código movido sin cambios desde src/reconstruccion.rs; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use crate::config::Config;
use crate::documento_logico::{Bloque, ElementoFila, Estilo, ParrafoTexto};
use crate::lineas::{hueco_entre, Corrida, VertAlign};
use crate::pdf_entrada::{Fragmento, ImagenExtraida};
use crate::reconstruccion_listas::fila_con_huecos;

/// Huecos verticales alrededor de imágenes (v0.19): recorre los
/// bloques ya ordenados de una página y, cuando una imagen sigue a
/// un párrafo o una tabla, o un párrafo sigue a una imagen, escribe
/// el hueco medido del PDF como espacio antes (de la imagen o del
/// párrafo). Sin esto, la portada de evolución salía ~83 pt más
/// compacta que el original: el título quedaba como último párrafo
/// de su lote (su después no se mide: el lote termina en la imagen)
/// y el autor no tenía antes (abre el lote siguiente).
/// - Párrafo → imagen: hueco = y0_imagen − (última base + descenso).
/// - Tabla → imagen: hueco = y0_imagen − (fondo estimado de la
///   última fila + descenso); el fondo se estima con el paso de
///   celda 1.2× porque medidas_fila solo guarda la primera base.
/// - Imagen → párrafo: hueco = primera base − fondo de la imagen −
///   ascenso del párrafo.
/// Solo se escribe si el destino no trae ya un antes medido y el
/// hueco es positivo. No toca dibujos anclados (posición absoluta),
/// ni cuadros de texto, ni la primera imagen de la página (su hueco
/// es el margen superior).
/// Post-pase de figuras en columna lateral (v0.31): un rectángulo de
/// color sólido (la columna lateral azul de una figura) que va seguido
/// de su figura y su leyenda sale como bloque azul vacío gigante en
/// el flujo, con la figura debajo y la leyenda como tira a todo lo
/// ancho. El rectángulo se suprime y la figura y la leyenda se
/// estrechan al ancho de la columna (sangrías) con el mismo fondo
/// azul, y la figura lleva keepNext para no partirse de su leyenda.
/// Solo si el rectángulo es una columna lateral (ancho ≤60% de la
/// página, alto ≥150 pt, relleno sólido) y la leyenda lleva su mismo
/// color de fondo. (v0.35) Un rectángulo puede llevar VARIAS figuras
/// (las Figuras 23.1 y 23.2 comparten la columna azul de la pág. 106
/// del Cosmos): antes solo se recogía la primera y el rectángulo se
/// suprimía, así que la segunda quedaba sin fondo y apilada en el
/// flujo. Ahora se recogen todos los pares (figura, leyenda) dentro
/// del alto del rectángulo antes de suprimirlo. Devuelve cuántas
/// columnas se recogieron.
pub(crate) fn recoger_figuras_en_columna(
    bloques: &mut Vec<(Bloque, f32)>,
    ancho_pagina: f32,
    alto_pagina: f32,
    margenes: (f32, f32, f32, f32),
) -> usize {
    let mut recogidas = 0usize;
    let mut i = 0usize;
    while i < bloques.len() {
        // ¿Es este bloque un rectángulo de columna lateral?
        // (v0.41, punto 2) La ventana de figuras se mide con el
        // rectángulo como se pintó (`rect_original`): el recorte
        // CropBox sube el borde superior a 180 pt y con la caja
        // recortada las figuras de arriba de la columna quedaban
        // fuera de la ventana y la columna no se suprimía (Cosmos:
        // 40 columnas en v0.39, 60 en v0.40). Las sangrías usan la
        // x y el ancho emitidos (visibles), que el recorte no mueve
        // en x; el borde inferior es el mismo en ambas cajas.
        let (x_rect, ancho_rect, y_rect_orig, alto_rect_orig, hex) =
            match &bloques[i].0 {
                Bloque::Forma {
                    forma: crate::pdf_entrada::FormaNativa::Rectangulo,
                    x_pt,
                    y_pt,
                    ancho_pt,
                    alto_pt,
                    color_relleno: Some((r, g, b)),
                    rect_original,
                    ..
                } if *ancho_pt <= 0.6 * ancho_pagina
                    && rect_original.map(|r| r.3 - r.1).unwrap_or(*alto_pt) >= 150.0 =>
                {
                    let (oy0, oalto) = rect_original
                        .map(|r| (r.1, r.3 - r.1))
                        .unwrap_or((*y_pt, *alto_pt));
                    (
                        *x_pt,
                        *ancho_pt,
                        oy0,
                        oalto,
                        format!("{:02X}{:02X}{:02X}", r, g, b),
                    )
                }
                _ => {
                    i += 1;
                    continue;
                }
            };
        // Todos los pares (figura, leyenda) dentro del alto del
        // rectángulo: la figura es un Bloque::Imagen cuya y cae dentro
        // del rectángulo; la leyenda, el párrafo con el mismo
        // sombreado cuya y cae justo bajo el pie de la figura (hasta
        // 60 pt por debajo). La búsqueda es geométrica (por y), no por
        // orden de bloques: los bloques de la página no van ordenados
        // por y (las imágenes de ancho completo van antes que el
        // rectángulo) y la leyenda puede quedar varios bloques después
        // de su figura (el texto del cuerpo se intercala por y).
        // (v0.35) Una figura MÁS ANCHA que la columna (la foto de la
        // Figura 23.2 mide 339 pt y la columna 205: la foto cruza la
        // columna y se extiende a la izquierda de ella) no se encoge
        // ni se estrecha — encogerla a 205 pt la deformaba en el
        // render —; solo su leyenda se recoge en la columna (el par
        // lleva None como figura). La foto queda como imagen normal a
        // su tamaño medido y la leyenda conserva su fondo azul.
        let fondo_rect = y_rect_orig + alto_rect_orig + 12.0;
        let mut pares: Vec<(Option<usize>, usize)> = Vec::new();
        let mut leyendas_usadas: Vec<usize> = Vec::new();
        // Figuras más anchas que la columna con leyenda recogida
        // (v0.43, Trabajador B): entran en la envoltura con su pie
        // (ver abajo), aunque no lleven las sangrías.
        let mut imagenes_anchas: Vec<usize> = Vec::new();
        // Imágenes dentro del rectángulo, en orden de y.
        // (v0.43, punto 2) También ImagenAnclada: bloques_para_banda
        // ya convirtió la fila que no cabía en ImagenAnclada antes de
        // que este pase corra (la Fig 15.4 quedaba con su bloque azul
        // vacío porque sus fotos ancladas no se encontraban aquí).
        let mut imgs: Vec<(usize, f32, f32, f32)> = bloques
            .iter()
            .enumerate()
            .filter_map(|(k, (b, y))| match b {
                Bloque::Imagen {
                    ancho_pt, alto_pt, ..
                } if *y >= y_rect_orig - 12.0 && *y <= fondo_rect => {
                    Some((k, *y, *ancho_pt, *alto_pt))
                }
                Bloque::ImagenAnclada {
                    ancho_pt, alto_pt, ..
                } if *y >= y_rect_orig - 12.0 && *y <= fondo_rect => {
                    Some((k, *y, *ancho_pt, *alto_pt))
                }
                _ => None,
            })
            .collect();
        imgs.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        for (idx_img, y_img, ancho_img, alto_img) in imgs {
            let pie_img = y_img + alto_img;
            // La leyenda: párrafo con el mismo sombreado, el primero
            // por y justo bajo el pie de la figura (hasta 60 pt).
            let mut mejor: Option<(usize, f32)> = None;
            for (m, (b, y)) in bloques.iter().enumerate() {
                if leyendas_usadas.contains(&m) {
                    continue;
                }
                if let Bloque::Parrafo { sombreado, .. } = b {
                    if sombreado.as_deref() == Some(hex.as_str()) {
                        let d = *y - pie_img;
                        if (-12.0..=60.0).contains(&d)
                            && mejor.map_or(true, |(_, d0)| d < d0)
                        {
                            mejor = Some((m, d));
                        }
                    }
                }
            }
            if let Some((idx_ley, _)) = mejor {
                leyendas_usadas.push(idx_ley);
                let figura = if ancho_img > ancho_rect {
                    // (v0.43, Trabajador B) La figura más ancha que
                    // la columna no se estrecha, pero SÍ entra en la
                    // envoltura de 1 columna con su pie (ver abajo):
                    // si queda fuera, la foto y el pie se parten
                    // entre páginas (Fig 15.4: foto en una página,
                    // pie solo en la siguiente).
                    imagenes_anchas.push(idx_img);
                    None
                } else {
                    Some(idx_img)
                };
                pares.push((figura, idx_ley));
            }
        }
        if pares.is_empty() {
            i += 1;
            continue;
        }
        // (v0.39) Sangrías que estrechan figura y leyenda al ancho de
        // la columna lateral, medidas sobre el ANCHO TOTAL (la región
        // del par es de 1 columna, ver abajo): una leyenda en una
        // columna de 206 pt recibe un indent derecho de ~355 pt y
        // queda a la izquierda con ese ancho. Antes se medían sobre
        // una mitad de 2 columnas (der=92 pt) y el par iba en una
        // sección a 2 columnas que LibreOffice equilibraba: la figura
        // caía en la columna 1 y la leyenda en la 2 (Figura 1.1 en
        // LO p18: bloque azul a la derecha, lejos de su foto).
        let ancho_texto = (ancho_pagina - margenes.3 - margenes.1).max(100.0);
        let x0 = margenes.3;
        let (col_x0, col_x1) = (x0, x0 + ancho_texto);
        let mut izq = (x_rect - col_x0).max(0.0);
        let mut der = (col_x1 - (x_rect + ancho_rect)).max(0.0);
        // Salvaguarda: dejar siempre al menos 40 pt de ancho de texto,
        // para que una leyenda nunca se estreche hasta desaparecer.
        let ancho_col = (col_x1 - col_x0).max(40.0);
        if izq + der > ancho_col - 40.0 {
            let f = (ancho_col - 40.0) / (izq + der).max(1.0);
            izq *= f;
            der *= f;
        }
        let sang_izq = if izq > 0.5 { Some(izq) } else { None };
        let sang_der = if der > 0.5 { Some(der) } else { None };
        // (v0.43, punto 2) El fondo de la figura NO es sombreado de
        // párrafo: un w:shd se extiende a todo el ancho de la sección
        // (el sombreado no respeta la sangría) y tapaba el cuerpo
        // reabierto a 2 columnas y el propio pie (Fig 47.3 en LO
        // p.244, Fig 23.5 sobre la tabla estelar). La figura y su pie
        // pierden el sombreado; el fondo lo da el rectángulo, que se
        // convierte en forma anclada detrás (ver abajo).
        for (idx_img, idx_ley) in &pares {
            if let Some(idx_img) = idx_img {
                if let Bloque::Imagen {
                    ancho_pt,
                    alto_pt,
                    sombreado,
                    sangria_izquierda_pt,
                    sangria_derecha_pt,
                    keep_next,
                    ..
                } = &mut bloques[*idx_img].0
                {
                    // Si la figura es más ancha que la columna, se encoge
                    // proporcionalmente para que quepa dentro de ella.
                    // (Aquí solo llegan figuras más angostas que el
                    // rectángulo; las más anchas van con None en el par
                    // y no se tocan.)
                    if *ancho_pt > ancho_rect && ancho_rect > 0.0 {
                        *alto_pt = *alto_pt * ancho_rect / *ancho_pt;
                        *ancho_pt = ancho_rect;
                    }
                    *sombreado = None;
                    *sangria_izquierda_pt = sang_izq;
                    *sangria_derecha_pt = sang_der;
                    *keep_next = true;
                }
            }
            if let Bloque::Parrafo {
                sombreado,
                sangria_izquierda_pt,
                sangria_derecha_pt,
                alineacion_derecha,
                ..
            } = &mut bloques[*idx_ley].0
            {
                // (v0.31) Se sobrescriben siempre: la leyenda puede traer
                // ya una sangría derecha de la reconstrucción (v0.18, borde
                // derecho sobre la imagen), medida sobre el ancho total;
                // dentro de una columna esa sangría es mayor que la columna
                // y la leyenda salía una letra por línea. La de la columna
                // lateral manda.
                // (v0.39) La sangría de la columna es un estrechamiento,
                // no una alineación: la leyenda sigue a la izquierda
                // (ver alineacion_derecha en documento_logico.rs).
                *sombreado = None;
                *sangria_izquierda_pt = sang_izq;
                *sangria_derecha_pt = sang_der;
                *alineacion_derecha = false;
            }
        }
        // (v0.39) El grupo figura+leyenda va envuelto en su propia
        // sección de 1 COLUMNA: la figura y su leyenda se apilan en
        // vertical, estrechadas por las sangrías al ancho de la columna
        // lateral. Antes la sección era a `cols` columnas (v0.36) y
        // LibreOffice la equilibraba: la figura en la columna 1 y la
        // leyenda en la 2 (Figura 1.1). Sin envoltura, el grupo caería
        // en la sección del cuerpo (a 2 columnas en muchas páginas) y
        // se partiría igual. El cierre se inserta primero (tras el
        // último bloque del grupo) y la apertura después (antes del
        // primero); el rectángulo se desplaza según ambas inserciones.
        let mut idxs: Vec<usize> = Vec::new();
        for (idx_img, idx_ley) in &pares {
            if let Some(idx_img) = idx_img {
                idxs.push(*idx_img);
            }
            idxs.push(*idx_ley);
        }
        // (v0.43, Trabajador B) Las figuras más anchas que la
        // columna entran en la envoltura con su pie: conservan su
        // tamaño (no llevan las sangrías de la columna) pero viajan
        // en la misma sección de 1 columna, para no partirse del pie.
        idxs.extend(imagenes_anchas.iter().copied());
        idxs.sort_unstable();
        let primero = idxs[0];
        let ultimo = *idxs.last().unwrap();
        let y_primero = bloques[primero].1;
        let y_ultimo = bloques[ultimo].1;
        // (v0.43, Trabajador B) Tramo vertical del grupo: de la
        // primera figura o leyenda a la última línea de la última
        // leyenda (+6 pt de respiro) o al pie de la última figura.
        // El fondo del grupo se recorta a este tramo (ver abajo): un
        // rectángulo de 475 pt que cubría toda la columna tapaba el
        // cuerpo reabierto bajo el grupo.
        let grupo_arriba = idxs
            .iter()
            .map(|k| bloques[*k].1)
            .fold(f32::INFINITY, f32::min);
        let mut grupo_abajo = y_ultimo;
        for k in &idxs {
            match &bloques[*k].0 {
                Bloque::Imagen { alto_pt, .. } => {
                    grupo_abajo = grupo_abajo.max(bloques[*k].1 + *alto_pt);
                }
                Bloque::ImagenAnclada { y_pt, alto_pt, .. } => {
                    grupo_abajo = grupo_abajo.max(*y_pt + *alto_pt);
                }
                Bloque::Parrafo { fin, .. } => {
                    grupo_abajo = grupo_abajo.max(fin.0 + 6.0);
                }
                _ => {}
            }
        }
        bloques.insert(
            ultimo + 1,
            (
                Bloque::CambioColumnas {
                    num: 1,
                    espacio_pt: 18.0,
                    ancho_pt: ancho_pagina,
                    alto_pt: alto_pagina,
                    minimo: false,
                },
                y_ultimo + 0.5,
            ),
        );
        bloques.insert(
            primero,
            (
                Bloque::CambioColumnas {
                    num: 1,
                    espacio_pt: 18.0,
                    ancho_pt: ancho_pagina,
                    alto_pt: alto_pagina,
                    minimo: false,
                },
                (y_primero - 0.5).max(0.0),
            ),
        );
        // (v0.43, punto 2) El rectángulo NO se suprime: se convierte
        // en forma anclada detrás (behindDoc=1) con su caja medida, y
        // es él quien da el fondo azul — no el sombreado de los
        // párrafos (ver arriba). Una forma detrás no tapa el cuerpo
        // que fluye sobre ella ni el pie de su propia figura. El
        // bloque queda en su sitio (no se avanza dos veces): el índice
        // siguiente es el del rectángulo + 1.
        let mut idx_rect = i;
        if ultimo + 1 <= idx_rect {
            idx_rect += 1;
        }
        if primero <= idx_rect {
            idx_rect += 1;
        }
        // (v0.43, Trabajador B) El fondo viaja con su grupo: se
        // mueve justo tras la apertura de la sección de 1 columna
        // (su párrafo portador es el primero del grupo) y se ancla a
        // ese párrafo (ver ancla_parrafo): anclado a la página con
        // su altura completa, al repaginar el Word caía sobre el
        // cuerpo de otra página (Fig 47.3, Fig 47.4). La y del
        // rectángulo en la lista pasa a ser la del grupo, para que el
        // pase de anclaje a párrafo mida dy desde ahí.
        if matches!(&bloques[idx_rect].0, Bloque::Forma { .. }) {
            let rect_bloque = bloques.remove(idx_rect);
            let mut destino = primero + 1;
            if idx_rect < primero + 1 {
                destino -= 1;
            }
            bloques.insert(destino, rect_bloque);
            idx_rect = destino;
            bloques[idx_rect].1 = grupo_arriba;
        }
        if let Bloque::Forma {
            anclado,
            detras,
            ancla_parrafo,
            ..
        } = &mut bloques[idx_rect].0
        {
            *anclado = true;
            *detras = true;
            *ancla_parrafo = true;
        }
        // (v0.43, punto 2) Rectángulos que solapan ≥80% con la caja
        // del rectángulo convertido (el marco de borde de la Fig 15.4
        // solapa su fondo sólido): se suprimen, no quedan como bloque
        // vacío aparte. Se quitan de mayor a menor índice para no
        // desplazar los pendientes; idx_rect se ajusta si alguno
        // estaba antes que él. La medida es la intersección sobre el
        // área de la menor de las dos cajas; la caja del rectángulo
        // convertido es la emitida (la de su Forma), no la pintada.
        let (rx0, ry0, rx1, ry1) = match &bloques[idx_rect].0 {
            Bloque::Forma {
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                ..
            } => (*x_pt, *y_pt, *x_pt + *ancho_pt, *y_pt + *alto_pt),
            _ => (x_rect, y_rect_orig, x_rect + ancho_rect, y_rect_orig + alto_rect_orig),
        };
        let area_rect = ((rx1 - rx0) * (ry1 - ry0)).max(1.0);
        let mut solapados: Vec<usize> = Vec::new();
        for (k, (b, _)) in bloques.iter().enumerate() {
            if k == idx_rect {
                continue;
            }
            if let Bloque::Forma {
                forma: crate::pdf_entrada::FormaNativa::Rectangulo,
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                ..
            } = b
            {
                let ix0 = x_pt.max(rx0);
                let iy0 = y_pt.max(ry0);
                let ix1 = (x_pt + ancho_pt).min(rx1);
                let iy1 = (y_pt + alto_pt).min(ry1);
                let inter = (ix1 - ix0).max(0.0) * (iy1 - iy0).max(0.0);
                let area_otro = (ancho_pt * alto_pt).max(1.0);
                if inter / area_otro.min(area_rect) >= 0.8 {
                    solapados.push(k);
                }
            }
        }
        solapados.sort_unstable_by(|a, b| b.cmp(a));
        for k in solapados {
            bloques.remove(k);
            if k < idx_rect {
                idx_rect -= 1;
            }
        }
        // (v0.43, Trabajador B) Recorte del fondo al tramo vertical
        // del grupo: arriba en la primera figura o leyenda, abajo en
        // la última línea de la última leyenda (+6 pt). El rectángulo
        // del PDF cubre toda la columna (475 pt) y su parte baja
        // caía sobre el cuerpo reabierto bajo el grupo; recortado,
        // el fondo cubre justo figura+pie y nada más. Va tras la
        // supresión de solapados (que mide con la caja sin recortar)
        // y antes de diferir la reapertura. Nunca más corto de 10 pt.
        // (v0.48, W2) Antes de recortar se guarda la caja medida
        // en `rect_original` (ver REGLA 2): el pase de anclaje
        // devuelve el borde inferior medido cuando la zona bajo el
        // grupo no trae texto que fluya sobre él; sin esta guarda
        // el borde medido se perdía con el recorte.
        if let Bloque::Forma {
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
            rect_original,
            ..
        } = &mut bloques[idx_rect].0
        {
            *rect_original = Some((*x_pt, *y_pt, *x_pt + *ancho_pt, *y_pt + *alto_pt));
            let nuevo_y = y_pt.max(grupo_arriba);
            let nuevo_fin = grupo_abajo.max(nuevo_y + 10.0);
            *y_pt = nuevo_y;
            *alto_pt = nuevo_fin - nuevo_y;
        }
        // (v0.43, punto 2) La reapertura a N columnas no puede empezar
        // dentro del tramo vertical del grupo figura: el cuerpo
        // reabierto fluiría sobre el fondo azul del grupo (la Fig
        // 47.3 tapaba la columna derecha del cuerpo en LO p.244, y la
        // Fig 47.4 la izquierda en LO p.242). Si un CambioColumnas a
        // N>=2 cae dentro del tramo, se difiere hasta después del
        // cierre del grupo; si su propio cierre no pasa del grupo (la
        // sección entera está dentro del tramo), la apertura se
        // elimina y ese cuerpo fluye en la sección de 1 columna del
        // grupo. El cierre del grupo se busca por su y (y_ultimo+0.5)
        // en vez de por índice, porque las supresiones de arriba ya
        // desplazaron la lista.
        loop {
            let Some(k) = bloques.iter().position(|(b, y)| {
                matches!(b, Bloque::CambioColumnas { num, .. } if *num >= 2)
                    && *y > y_primero
                    && *y <= y_ultimo + 0.5
            }) else {
                break;
            };
            // ¿El cierre de esa sección N pasa del grupo? Es el primer
            // CambioColumnas num=1 tras la apertura con y mayor que el
            // cierre del grupo.
            let cierra_fuera = (k + 1..bloques.len()).any(|m| {
                matches!(&bloques[m].0, Bloque::CambioColumnas { num, .. } if *num == 1)
                    && bloques[m].1 > y_ultimo + 0.5
            });
            if !cierra_fuera {
                bloques.remove(k);
                if k < idx_rect {
                    idx_rect -= 1;
                }
                continue;
            }
            let mut bloque = bloques.remove(k);
            bloque.1 = y_ultimo + 1.0;
            if k < idx_rect {
                idx_rect -= 1;
            }
            let pos = match bloques.iter().position(|(b, y)| {
                matches!(b, Bloque::CambioColumnas { num, .. } if *num == 1)
                    && (*y - (y_ultimo + 0.5)).abs() < 0.01
            }) {
                // La búsqueda ya corre sobre la lista sin la apertura
                // (se quitó antes): c es el índice actual del cierre.
                Some(c) => c + 1,
                None => bloques.len(),
            };
            bloques.insert(pos, bloque);
            if pos <= idx_rect {
                idx_rect += 1;
            }
        }
        i = idx_rect + 1;
        recogidas += pares.len();
    }
    recogidas
}

/// Rectángulos de fondo anclados detrás del texto (v0.43, punto 2).
/// Un rectángulo de relleno sólido anclado (fondo de columna de
/// figuras, banda, tarjeta) es un FONDO: si queda delante del texto
/// (behindDoc=0), lo tapa — el cuerpo que fluye sobre él sale cortado
/// a mitad de palabra (la Fig 47.3 en LO p.242: el rectángulo de la
/// columna derecha, anclado por su página de origen, caía sobre el
/// cuerpo de la página vecina al repaginar el Word). La regla es
/// general y no depende de qué pase ancló el rectángulo (recoger,
/// banda, diapositiva): un relleno sólido anclado va detrás del
/// texto, siempre. No toca los rectángulos en línea ni los de solo
/// trazo (marcos), ni cambia el orden entre formas (eso lo manda
/// relativeHeight, no behindDoc). Devuelve cuántos corrigió.
pub(crate) fn fondos_detras(bloques: &mut [(Bloque, f32)]) -> usize {
    let mut corregidos = 0usize;
    for (b, _) in bloques.iter_mut() {
        if let Bloque::Forma {
            forma,
            anclado,
            detras,
            color_relleno,
            ..
        } = b
        {
            if *anclado
                && !*detras
                && *forma == crate::pdf_entrada::FormaNativa::Rectangulo
                && color_relleno.is_some()
            {
                *detras = true;
                corregidos += 1;
            }
        }
    }
    corregidos
}

/// (v0.61, R14) Un rectángulo anclado con relleno que es el fondo de
/// una fila de tabla no se emite también como forma: la fila ya lleva
/// ese fondo como sombreado de celda y la forma duplicada se sale de
/// la tabla (oficio-3: la banda azul del encabezado, de 504 pt, sobresale
/// a la derecha de la tabla medida en 412,5 pt) y no viaja con su fila
/// cuando el encabezado se repite. Se quita la forma solo cuando
/// coincide con una fila sombreada del mismo color (mismo centro
/// vertical, la banda cubre el ancho de la tabla y altura parecida):
/// sin sombreado en la fila, la forma se conserva (es el único fondo).
/// Va tras fondos_detras y antes de anclar_a_parrafo, con las
/// coordenadas todavía absolutas de página. Devuelve cuántas quitó.
pub(crate) fn quitar_fondos_duplicados_de_tabla(bloques: &mut Vec<(Bloque, f32)>) -> usize {
    use crate::documento_logico::Celda;
    // (x de la tabla, centro vertical de la fila, derecha de la
    // tabla, alto de la fila, color hex del sombreado) por cada fila
    // sombreada de cada tabla de la página.
    let mut filas_sombreadas: Vec<(f32, f32, f32, f32, String)> = Vec::new();
    for (b, _) in bloques.iter() {
        if let Bloque::Tabla {
            x_pt,
            anchos_pt,
            encabezado,
            filas,
            medidas_fila,
            relleno_vertical_pt,
            ..
        } = b
        {
            let Some(x_tabla) = *x_pt else {
                continue;
            };
            let ancho_tabla: f32 = anchos_pt.iter().sum();
            let n_medidas = medidas_fila.len();
            for (i, (y_base, n_base, tam)) in medidas_fila.iter().enumerate() {
                // medidas_fila incluye el encabezado como fila 0
                // cuando existe; si no, la fila i es filas[i].
                let celdas: &[Celda] = if encabezado.is_some() {
                    if i == 0 {
                        encabezado.as_ref().unwrap()
                    } else {
                        filas.get(i - 1).map(|f| f.as_slice()).unwrap_or(&[])
                    }
                } else {
                    filas.get(i).map(|f| f.as_slice()).unwrap_or(&[])
                };
                let Some(color) = celdas.iter().find_map(|c| c.sombreado.clone()) else {
                    continue;
                };
                let arriba = y_base - tam;
                let abajo = if i + 1 < n_medidas {
                    medidas_fila[i + 1].0 - medidas_fila[i + 1].2
                } else {
                    arriba
                        + (*n_base as f32).max(1.0) * 1.2 * tam.max(6.0)
                        + *relleno_vertical_pt
                };
                filas_sombreadas.push((
                    x_tabla,
                    (arriba + abajo) / 2.0,
                    x_tabla + ancho_tabla,
                    abajo - arriba,
                    color,
                ));
            }
        }
    }
    if filas_sombreadas.is_empty() {
        return 0;
    }
    let antes = bloques.len();
    bloques.retain(|(b, _)| {
        if let Bloque::Forma {
            forma: crate::pdf_entrada::FormaNativa::Rectangulo,
            anclado: true,
            color_relleno: Some((r, g, bcol)),
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
            ..
        } = b
        {
            let hex = format!("{:02X}{:02X}{:02X}", r, g, bcol);
            let centro_y = *y_pt + *alto_pt / 2.0;
            let duplicada = filas_sombreadas.iter().any(
                |(x_tabla, centro_fila, derecha_tabla, alto_fila, color)| {
                    *color == hex
                        && (centro_y - *centro_fila).abs() <= 6.0
                        && (*alto_pt - *alto_fila).abs() <= 12.0
                        && *x_pt <= *x_tabla + 4.0
                        && *x_pt + *ancho_pt >= *derecha_tabla - 4.0
                },
            );
            !duplicada
        } else {
            true
        }
    });
    antes - bloques.len()
}

/// Cajas de los fondos anclados de una página (v0.48, W2): un
/// rectángulo sólido anclado detrás del texto es fondo real — un
/// texto claro que cae sobre él conserva su color medido del PDF
/// (REGLA 1: «Un texto claro que cae sobre un rectángulo sólido
/// anclado detrás del texto conserva su color medido del PDF: el
/// rectángulo es su fondo, no una ausencia de fondo»). Se usa en el
/// post-pase de texto claro de la página: el pie de una figura
/// perdió su sombreado en `recoger_figuras_en_columna` (el
/// rectángulo da el fondo, no el sombreado) y sin su caja aquí el
/// post-pase oscurecía su texto blanco a negro (Fig 47.3, Fig
/// 15.4). Las cajas van en coordenadas del PDF, como las tarjetas.
pub(crate) fn cajas_fondos_anclados(bloques: &[(Bloque, f32)]) -> Vec<(f32, f32, f32, f32)> {
    let mut cajas = Vec::new();
    for (b, _) in bloques {
        // (v0.78, R91) Cualquier forma con relleno anclada detrás
        // del texto es fondo, no solo el rectángulo: el panel de
        // portada con esquinas redondeadas y la píldora ovalada con
        // texto blanco dentro no contaban como fondo y el post-pase
        // oscurecía su texto a negro sobre el color.
        if let Bloque::Forma {
            forma,
            anclado: true,
            color_relleno: Some(_),
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
            ..
        } = b
        {
            if *forma != crate::pdf_entrada::FormaNativa::Linea {
                cajas.push((*x_pt, *y_pt, *x_pt + *ancho_pt, *y_pt + *alto_pt));
            }
        }
    }
    cajas
}

/// Anclas relativas al párrafo (v0.43, Trabajador B): convierte las
/// coordenadas absolutas de página de las formas e imágenes marcadas
/// con `ancla_parrafo` en desplazamientos desde su párrafo portador
/// (dx desde el margen izquierdo, dy desde la parte superior del
/// párrafo), y reserva en el flujo la altura que ocupan las fotos
/// ancladas, para que el texto que sigue no se les monte encima.
///
/// El problema que resuelve: una figura anclada a la página con su
/// posición del PDF se dibuja en esa posición absoluta aunque su
/// párrafo portador haya caído en otra página al repaginar el Word
/// (las fotos de la Fig 17.1 tapaban el cuerpo; los fondos de la
/// Fig 47.3 tapaban la columna derecha). Anclada a su párrafo, la
/// figura viaja con el flujo: su portador es el primer párrafo del
/// grupo, y el desplazamiento reproduce su posición dentro del grupo.
///
/// Además, una foto anclada no ocupa sitio en el flujo: sin reserva,
/// el pie y el cuerpo fluirían justo bajo el portador (1 pt) y se
/// montarían sobre la foto. Tras cada racha de portadores que
/// contenga fotos relativas se inserta un Espaciador, pero solo
/// cuando el bloque siguiente va DEBAJO de las fotos (es su pie, o
/// su y queda a la altura del pie de la última foto o más abajo):
/// el hueco es la distancia medida hasta ese bloque (su y menos la y
/// de la racha, menos 1 pt del portador), con un mínimo del alto de
/// las fotos, para que el pie arranque a su altura medida del PDF.
/// Si el bloque siguiente es texto lateral (su y cae dentro del
/// alto de las fotos: va al lado, no debajo), no se reserva nada —
/// ese texto fluye al lado de las fotos, estrechado por sus
/// sangrías, como antes. Si la racha es lo último de la página,
/// nada la sigue en esa página y tampoco hace falta reservar.
///
/// Recibe los bloques de la página ya definitivos (tras todos los
/// post-pases) y los márgenes del documento. Devuelve cuántas anclas
/// convirtió, cuántos espaciadores insertó y cuántos fondos se
/// re-anclaron a su pie. Solo en modo fiel.
///
/// (v0.47, WA) REGLA: «Un fondo anclado a párrafo (rectángulo
/// sólido detrás del texto) cuyo borde inferior coincide con el pie
/// de su figura se ancla a ese pie: su bloque se mueve justo antes
/// del párrafo del pie y su dy pasa a ser la distancia medida entre
/// el borde superior del fondo y la primera línea del pie
/// (negativa si el fondo empieza por encima del pie), más lo que
/// LibreOffice interpone entre el portador y el texto del pie (el
/// portador de 1 pt, el espacio-antes del pie y el ascenso de su
/// primera línea).» El dy medido desde el portador del grupo falla
/// porque LibreOffice refluye entre el portador y el pie (párrafos
/// de cuerpo de la otra columna y espaciadores entre ambos): la
/// barra de la Fig 47.3 (dy=177,9) caía ~175 pt por encima de su
/// pie, sobre dos líneas del cuerpo, y el fondo alto de la Fig
/// 15.4 dejaba su pie en blanco (los espaciadores lo empujan
/// ~129 pt). Anclado al pie, el fondo viaja con él y el reflujo
/// de arriba no lo mueve. Solo se
/// re-ancla si el pie es el ÚNICO pie dentro del tramo vertical del
/// fondo, cae dentro de su ancho y el fondo termina en su borde
/// inferior (±12 pt): un fondo de grupo con varios pies, o una
/// tarjeta cuyo último contenido no es el pie, conserva su ancla
/// actual. El dy negativo está verificado en LibreOffice con un
/// docx mínimo (dy=-100 dibuja el rectángulo 100 pt por encima de
/// su portador, detrás del texto) y el escritor lo emite tal cual
/// (no lo topa a 0 cuando `ancla_parrafo` es true).
/// Palabras de un texto, con las partidas por guión pegadas: una
/// palabra que termina en '-' se une a la siguiente sin espacio (el
/// párrafo ya trae la palabra unida; el fragmento aún trae el guión
/// al final del renglón).
fn palabras_pegadas(texto: &str) -> Vec<String> {
    let mut palabras: Vec<String> = Vec::new();
    let mut pega = String::new();
    for p in texto.split_whitespace() {
        if let Some(sin_guion) = p.strip_suffix('-') {
            pega.push_str(sin_guion);
        } else if !pega.is_empty() {
            pega.push_str(p);
            palabras.push(std::mem::take(&mut pega));
        } else {
            palabras.push(p.to_string());
        }
    }
    if !pega.is_empty() {
        palabras.push(pega);
    }
    palabras
}

/// Fragmentos del PDF que forman un párrafo: los de sus baselines
/// (primera base, paso medido, última base) cuyo texto, en orden de
/// x, reproduce las palabras del párrafo. Sin coincidencia exacta
/// de palabras no se devuelve nada: un fragmento de otra columna a
/// la misma altura no se cuela. Solo texto horizontal.
///
/// (v0.67, R49) Qué pasa: en una página multicolumna, la baseline
/// del párrafo mezcla las columnas — a la misma altura hay texto de
/// la otra columna — y la igualdad exacta de palabras fallaba
/// aunque el párrafo estuviera entero dentro de su panel/figura.
/// Por qué: se comparaba contra TODOS los fragmentos de la baseline
/// en la página, sin ventana. Ahora el llamador pasa la caja del
/// dibujo/forma destino (`caja`: x, y, ancho, alto; la de la página
/// si no hay destino) y solo entran los fragmentos cuyo centro cae
/// dentro de ella — el mismo criterio de centro que la comprobación
/// posterior (`centros_dentro_de_forma` y el «dentro» de R23, que
/// sigue aplicándose tal cual). La igualdad exacta no se afloja:
/// dentro de la ventana, las palabras deben reproducir el párrafo.
fn fragmentos_de_parrafo<'a>(
    texto_parrafo: &str,
    y_inicio: f32,
    fin: (f32, f32),
    paso_linea_pt: f32,
    fragmentos: &'a [Fragmento],
    caja: (f32, f32, f32, f32),
    es_lista: bool,
) -> Option<Vec<&'a Fragmento>> {
    if fin.0 <= 0.0 {
        return None;
    }
    let palabras = palabras_pegadas(texto_parrafo);
    if palabras.is_empty() {
        return None;
    }
    let mut bases: Vec<f32> = vec![y_inicio];
    if paso_linea_pt > 0.0 {
        let mut b = y_inicio + paso_linea_pt;
        while b < fin.0 - 0.5 {
            bases.push(b);
            b += paso_linea_pt;
        }
        if (fin.0 - y_inicio).abs() > 0.5 {
            bases.push(fin.0);
        }
    }
    let mut hallados: Vec<&Fragmento> = Vec::new();
    for base in &bases {
        let base = *base;
        let mut linea: Vec<&Fragmento> = fragmentos
            .iter()
            .filter(|f| {
                // (v0.67, R49) Ventana de la caja destino: centro
                // dentro, como en centros_dentro_de_forma.
                let cx = f.x + f.ancho / 2.0;
                let cy = f.y - f.tamano / 2.0;
                !f.texto.trim().is_empty()
                    && f.angulo == 0.0
                    && !f.vertical
                    && (f.y - base).abs() <= 1.0
                    && cx >= caja.0
                    && cx <= caja.0 + caja.2
                    && cy >= caja.1
                    && cy <= caja.1 + caja.3
            })
            .collect();
        linea.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
        if linea.is_empty() {
            return None;
        }
        hallados.extend(linea);
    }
    let texto_frags: String = hallados
        .iter()
        .map(|f| f.texto.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    // (v0.68, R51) Qué pasa: los fragmentos sí reproducen el
    // párrafo, pero la igualdad por palabras fallaba por la
    // colocación de espacios — el párrafo reconstruido une con la
    // regla de hueco de palabra («image-url», CJK sin espacios) y
    // los fragmentos se unen con espacio siempre («image - url»,
    // «1992 年 6 月»). Por qué importa: el párrafo quedaba suelto
    // aunque estuviera entero dentro de su panel/figura. La
    // identidad es la secuencia de caracteres sin espacios (los
    // fragmentos ya están acotados por baselines y ventana); en un
    // ítem de lista se admite además el marcador inicial en los
    // fragmentos («4.») que el párrafo no lleva porque lo genera
    // la numeración de Word.
    let sin_espacios = |t: &str| -> String {
        t.chars().filter(|c| !c.is_whitespace()).collect()
    };
    let compacto_parrafo = sin_espacios(texto_parrafo);
    let mut compacto_frags = sin_espacios(&texto_frags);
    if es_lista && compacto_frags != compacto_parrafo {
        let resto = compacto_frags
            .strip_prefix(|c: char| c.is_ascii_digit())
            .map(|r| r.trim_start_matches(|c: char| c.is_ascii_digit()))
            .and_then(|r| r.strip_prefix(['.', ')']))
            .or_else(|| compacto_frags.strip_prefix(['•', '·', '-', '–']))
            .or_else(|| {
                let mut chars = compacto_frags.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), Some(d)) if c.is_alphabetic() && (d == '.' || d == ')') => {
                        Some(chars.as_str())
                    }
                    _ => None,
                }
            });
        if let Some(resto) = resto {
            compacto_frags = resto.to_string();
        }
    }
    if compacto_frags == compacto_parrafo {
        Some(hallados)
    } else {
        if std::env::var_os("NWISH_DEBUG_FRAGMENTOS").is_some() {
            eprintln!(
                "[fragmentos] no casa: parrafo {:?} frags {:?} bases {:?} fin {:?} paso {:.1}",
                texto_parrafo, texto_frags, bases, fin, paso_linea_pt
            );
        }
        None
    }
}

/// ¿Caen todos los centros de `fragmentos` dentro de la forma (caja
/// x_pt/y_pt/ancho_pt/alto_pt, y hacia abajo)? Rectángulo: dentro de
/// la caja. Elipse: la caja ES la elipse. Triángulo: test
/// baricéntrico con los vértices de la primera polilínea (en
/// coordenadas locales a la caja). Una línea no tiene interior.
fn centros_dentro_de_forma(
    forma: crate::pdf_entrada::FormaNativa,
    x_pt: f32,
    y_pt: f32,
    ancho_pt: f32,
    alto_pt: f32,
    polilineas: &[Vec<(f32, f32)>],
    fragmentos: &[&Fragmento],
) -> bool {
    use crate::pdf_entrada::FormaNativa;
    if fragmentos.is_empty() {
        return false;
    }
    let dentro = |cx: f32, cy: f32| -> bool {
        match forma {
            FormaNativa::Rectangulo => {
                cx >= x_pt
                    && cx <= x_pt + ancho_pt
                    && cy >= y_pt
                    && cy <= y_pt + alto_pt
            }
            FormaNativa::Elipse => {
                if ancho_pt <= 0.0 || alto_pt <= 0.0 {
                    return false;
                }
                let ex = x_pt + ancho_pt / 2.0;
                let ey = y_pt + alto_pt / 2.0;
                let rx = ancho_pt / 2.0;
                let ry = alto_pt / 2.0;
                ((cx - ex) / rx).powi(2) + ((cy - ey) / ry).powi(2) <= 1.0
            }
            FormaNativa::Triangulo => {
                let Some(pts) = polilineas.first() else {
                    return false;
                };
                if pts.len() < 3 {
                    return false;
                }
                let v = [
                    (x_pt + pts[0].0, y_pt + pts[0].1),
                    (x_pt + pts[1].0, y_pt + pts[1].1),
                    (x_pt + pts[2].0, y_pt + pts[2].1),
                ];
                let signo = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
                    (a.0 - c.0) * (b.1 - c.1) - (b.0 - c.0) * (a.1 - c.1)
                };
                let d1 = signo((cx, cy), v[0], v[1]);
                let d2 = signo((cx, cy), v[1], v[2]);
                let d3 = signo((cx, cy), v[2], v[0]);
                let neg = d1 < -0.01 || d2 < -0.01 || d3 < -0.01;
                let pos = d1 > 0.01 || d2 > 0.01 || d3 > 0.01;
                !(neg && pos)
            }
            FormaNativa::Linea => false,
            // (v0.66, R44) Forma libre: dentro si el centro cae en
            // algún subcamino cerrado (ray casting par-impar); un
            // conector abierto no contiene texto.
            FormaNativa::Libre => polilineas.iter().any(|p| {
                if p.len() < 4 {
                    return false;
                }
                let cerrado = ((p[0].0 - p[p.len() - 1].0).powi(2)
                    + (p[0].1 - p[p.len() - 1].1).powi(2))
                .sqrt()
                    <= 0.05;
                if !cerrado {
                    return false;
                }
                let (lx, ly) = (cx - x_pt, cy - y_pt);
                let mut dentro = false;
                let mut j = p.len() - 2;
                for i in 0..p.len() - 1 {
                    let (xi, yi) = p[i];
                    let (xj, yj) = p[j];
                    if (yi > ly) != (yj > ly)
                        && lx < (xj - xi) * (ly - yi) / (yj - yi) + xi
                    {
                        dentro = !dentro;
                    }
                    j = i;
                }
                dentro
            }),
        }
    };
    fragmentos.iter().all(|f| {
        let cx = f.x + f.ancho / 2.0;
        let cy = f.y - f.tamano / 2.0;
        dentro(cx, cy)
    })
}

/// Texto dentro de una forma (v0.60, R12; v0.61, R14): una forma en línea con
/// fragmentos de texto cuyo centro cae dentro de ella debe emitir
/// esos fragmentos dentro de la forma (txbxContent), porque en el
/// PDF el texto está dentro por geometría y en el DOCX esa relación
/// no se conserva en ningún otro sitio. Solo modo fiel. Para cada
/// forma en línea que no sea fondo (anclado==false &&
/// detras==false) — y, desde v0.61, para cada panel anclado
/// (rectángulo anclado con relleno, alto ≤60 pt y ancho ≥60% de la
/// página, como mucho 2 párrafos) — y cada párrafo posterior, se recuperan sus
/// fragmentos del PDF (por baselines + texto) y, si TODOS sus
/// centros caen dentro de la forma, el párrafo se mueve a
/// `texto_dentro` de la forma y se elimina del flujo. Si solo parte
/// cae dentro, o es pie de figura, o es un título por rol de
/// estructura, se deja (límite declarado, no se mueven parciales).
/// Un título por tamaño (sin rol) sí se mueve: el rótulo de una
/// elipse es texto de la forma aunque salga como Heading por su
/// tamaño y su negrita — pero solo si comparte la alineación del
/// texto ya recogido en la forma (mismo borde izquierdo, mismo
/// centro o mismo borde derecho, ±10 pt): un título de sección que
/// solapa la curva de una elipse grande por debajo (doc 2, «Ventas
/// por región» bajo la elipse) no comparte alineación con los dos
/// rótulos centrados y se queda en el flujo. Si el título es lo
/// primero que recoge la forma, entra sin contraste (límite
/// declarado: un título de flujo que solapara la forma antes que su
/// propio texto se lo tragaría). Devuelve cuántos párrafos se
/// recogieron.
pub(crate) fn recoger_texto_en_formas(
    bloques: &mut Vec<(Bloque, f32)>,
    fragmentos: &[Fragmento],
    ancho_pagina_pt: f32,
) -> usize {
    let mut movimientos: Vec<(usize, usize, ParrafoTexto)> = Vec::new();
    let mut reclamados: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for i in 0..bloques.len() {
        let (forma, x_pt, y_pt, ancho_pt, alto_pt, polilineas, es_panel_anclado) = match &bloques[i].0 {
            Bloque::Forma {
                forma,
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                polilineas,
                anclado,
                detras,
                color_relleno,
                ..
            } => {
                // En línea y sin fondo (lo de siempre), o panel
                // anclado (v0.61, R14): un rectángulo anclado con
                // relleno, bajo (≤60 pt) y ancho (≥60% de la página,
                // la misma medida que el panel corto de R11) es un
                // panel — su texto va dentro de la forma, no como
                // párrafo suelto bajo ella (el panel NUEVO de
                // oficio-2: el párrafo suelto con antes=18 pt +
                // línea 12 pt se salía 1 pt por debajo de su banda
                // de 30 pt). Un fondo anclado estrecho o alto es una
                // banda: su texto fluye encima y no se recoge.
                let en_linea = !*anclado && !*detras;
                let panel_anclado = *anclado
                    && *forma == crate::pdf_entrada::FormaNativa::Rectangulo
                    && color_relleno.is_some()
                    && *alto_pt <= 60.0
                    && *ancho_pt >= 0.6 * ancho_pagina_pt;
                if !en_linea && !panel_anclado {
                    continue;
                }
                (
                    *forma,
                    *x_pt,
                    *y_pt,
                    *ancho_pt,
                    *alto_pt,
                    polilineas.clone(),
                    panel_anclado,
                )
            }
            _ => continue,
        };
        // Vanos (x0, x1) del texto ya recogido en esta forma: el
        // texto de una forma es un solo bloque con una alineación;
        // un título que no la comparte es texto de flujo que la
        // solapa, no texto de la forma (ver el comentario de la fn).
        let mut recogidos: Vec<(f32, f32)> = Vec::new();
        // (v0.61, R14) Un panel anclado recoge como mucho 2
        // párrafos: su texto es un rótulo corto; si cupieran más,
        // es cuerpo que fluye sobre un fondo, no texto del panel.
        let mut recogidos_panel = 0usize;
        for j in (i + 1)..bloques.len() {
            if reclamados.contains(&j) {
                continue;
            }
            if es_panel_anclado && recogidos_panel >= 2 {
                break;
            }
            let (corridas, estilo, lista, centrado, titulo_por_rol, fin, paso_linea_pt) =
                match &bloques[j].0 {
                    Bloque::Parrafo {
                        corridas,
                        estilo,
                        lista,
                        centrado,
                        titulo_por_rol,
                        fin,
                        paso_linea_pt,
                        ..
                    } => (
                        corridas,
                        *estilo,
                        *lista,
                        *centrado,
                        *titulo_por_rol,
                        *fin,
                        *paso_linea_pt,
                    ),
                    _ => continue,
                };
            if es_pie_figura(&bloques[j].0) || titulo_por_rol {
                continue;
            }
            let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
            // (v0.67, R49) Ventana: la caja de la forma destino.
            let Some(frags) = fragmentos_de_parrafo(
                &texto,
                bloques[j].1,
                fin,
                paso_linea_pt,
                fragmentos,
                (x_pt, y_pt, ancho_pt, alto_pt),
                lista.is_some(),
            ) else {
                continue;
            };
            if !centros_dentro_de_forma(
                forma,
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                &polilineas,
                &frags,
            ) {
                continue;
            }
            // (v0.60, R12) Un título por tamaño solo entra si
            // comparte la alineación del texto ya recogido en la
            // forma (mismo borde izquierdo, centro o borde derecho,
            // ±10 pt); si la forma aún no recogió nada, entra.
            let x0 = frags.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
            let x1 = frags
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(f32::NEG_INFINITY, f32::max);
            if matches!(
                estilo,
                Estilo::Titulo1 | Estilo::Titulo2 | Estilo::Titulo3
            ) && !recogidos.is_empty()
            {
                let centro = (x0 + x1) / 2.0;
                let comparte = recogidos.iter().any(|(c0, c1)| {
                    (x0 - c0).abs() <= 10.0
                        || (centro - (c0 + c1) / 2.0).abs() <= 10.0
                        || (x1 - c1).abs() <= 10.0
                });
                if !comparte {
                    continue;
                }
            }
            recogidos.push((x0, x1));
            if es_panel_anclado {
                recogidos_panel += 1;
            }
            // (v0.77, R82) Centrado medido: si el centro del texto
            // coincide con el centro de la forma (±3 pt), el
            // párrafo dentro va centrado aunque el de origen no lo
            // trajera marcado (Betsabé salía 7–12 pt a la
            // izquierda dentro de su cápsula).
            let centrado = centrado
                || ((x0 + x1) / 2.0 - (x_pt + ancho_pt / 2.0)).abs() <= 3.0;
            movimientos.push((
                i,
                j,
                ParrafoTexto {
                    corridas: corridas.clone(),
                    estilo,
                    lista,
                    centrado,
                },
            ));
            reclamados.insert(j);
        }
    }
    if movimientos.is_empty() {
        return 0;
    }
    let n = movimientos.len();
    for (i, _, par) in &movimientos {
        if let Bloque::Forma { texto_dentro, .. } = &mut bloques[*i].0 {
            texto_dentro.push(par.clone());
        }
    }
    let mut a_borrar: Vec<usize> = movimientos.iter().map(|(_, j, _)| *j).collect();
    a_borrar.sort_unstable();
    a_borrar.dedup();
    for j in a_borrar.into_iter().rev() {
        bloques.remove(j);
    }
    n
}

/// (v0.72, R58) Nombre dentro de su caja de diagrama: en un
/// diagrama (organigrama, mapa de conceptos) cada nombre vive
/// dentro de una forma cerrada redondeada, pero la reconstrucción
/// emitía la forma anclada por un lado y el nombre por otro — en
/// una celda de la tabla-rejilla que la detección de tablas ve en
/// la retícula de nombres, o como párrafo del flujo — y al
/// repaginar Word forma y nombre se separaban: cajas vacías,
/// nombres flotando fuera, partidos por la columna estrecha de su
/// celda («Jaco b») y encimados con la sección siguiente (video
/// del usuario en Word real, 2026-12-13). Regla general: un texto
/// corto (≤5 palabras, una línea) cuyo fragmento del PDF cae
/// entero dentro de una forma cerrada anclada pequeña/mediana tipo
/// caja de diagrama (30–320 × 12–90 pt, sin texto ya dentro, no
/// fondo, no hermana de racimo) es el texto DE esa forma y se
/// emite en su txbxContent centrado, para que viajen juntos.
/// Abstención si el texto cae en dos cajas parecidas (área ratio
/// <2: no se sabe de cuál es; una caja dentro de un panel grande
/// no compite, el panel no es caja elegible por alto) o si la caja
/// ya reclamó otro texto. La celda de origen queda vacía y sin
/// sombreado (la rejilla conserva su altura en el flujo; el
/// nombre ya no se parte por su columna). Solo modo fiel (lo
/// llama reconstruir_pagina bajo esa guarda). Devuelve cuántos
/// textos se movieron. Depuración con NWISH_DEBUG_CAJAS=1: cuenta
/// candidatos dentro de caja (la métrica «nombres fuera de su
/// forma» antes) y movidos (después = candidatos − movidos).
pub(crate) fn recoger_nombres_en_cajas(
    bloques: &mut Vec<(Bloque, f32)>,
    fragmentos: &[Fragmento],
) -> usize {
    use crate::pdf_entrada::FormaNativa;
    // Cajas elegibles: (índice, forma, x, y, ancho, alto, polilíneas).
    let mut cajas: Vec<(usize, FormaNativa, f32, f32, f32, f32, Vec<Vec<(f32, f32)>>)> =
        Vec::new();
    for (i, (b, _)) in bloques.iter().enumerate() {
        if let Bloque::Forma {
            forma,
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
            detras,
            polilineas,
            texto_dentro,
            de_racimo,
            ..
        } = b
        {
            let cerrada = match forma {
                FormaNativa::Rectangulo | FormaNativa::Elipse => true,
                FormaNativa::Libre => polilineas.iter().any(|p| {
                    p.len() >= 4
                        && ((p[0].0 - p[p.len() - 1].0).powi(2)
                            + (p[0].1 - p[p.len() - 1].1).powi(2))
                        .sqrt()
                            <= 0.05
                }),
                _ => false,
            };
            // Anclada o en línea: en este punto del pase la forma
            // aún puede ir en línea (el anclaje v0.53 va después);
            // en ambos casos el nombre dentro de la forma viaja
            // con ella y fuera se separa al repaginar.
            if !*detras
                && !*de_racimo
                && texto_dentro.is_empty()
                && cerrada
                && (22.0..=320.0).contains(ancho_pt)
                && (12.0..=90.0).contains(alto_pt)
            {
                cajas.push((
                    i,
                    *forma,
                    *x_pt,
                    *y_pt,
                    *ancho_pt,
                    *alto_pt,
                    polilineas.clone(),
                ));
            }
        }
    }
    if cajas.is_empty() {
        return 0;
    }
    let debug = std::env::var_os("NWISH_DEBUG_CAJAS").is_some();
    let mut candidatos = 0usize;
    // Caja destino de un centro: la elegible más pequeña que lo
    // contiene; abstención si otra parecida también lo contiene.
    let destino = |cx: f32, cy: f32, frags: &[&Fragmento]| -> Option<usize> {
        let mut dentro: Vec<usize> = cajas
            .iter()
            .enumerate()
            .filter(|(_, (_, forma, x, y, ancho, alto, polilineas))| {
                centros_dentro_de_forma(*forma, *x, *y, *ancho, *alto, polilineas, frags)
                    && cx >= *x
                    && cx <= x + ancho
                    && cy >= *y
                    && cy <= y + alto
            })
            .map(|(k, _)| k)
            .collect();
        if dentro.is_empty() {
            return None;
        }
        dentro.sort_by(|a, b| {
            let area = |k: &usize| cajas[*k].4 * cajas[*k].5;
            area(a).partial_cmp(&area(b)).unwrap_or(std::cmp::Ordering::Equal)
        });
        if dentro.len() > 1 {
            let (a0, a1) = (
                cajas[dentro[0]].4 * cajas[dentro[0]].5,
                cajas[dentro[1]].4 * cajas[dentro[1]].5,
            );
            if a1 < a0 * 2.0 {
                // (v0.75, R70) Dos cajas parecidas que contienen
                // el centro suelen ser el relleno y el contorno
                // de la MISMA cápsula pintados como trazos
                // separados: abstenerse dejaba la fila tapada
                // por cápsulas vacías. Dueña la forma superior
                // (pintada después, mayor índice), como el
                // desempate R66 de VERA.
                let superior = dentro
                    .iter()
                    .filter(|k| cajas[**k].4 * cajas[**k].5 < a0 * 2.0)
                    .map(|k| cajas[*k].0)
                    .max()
                    .unwrap();
                return Some(superior);
            }
        }
        Some(cajas[dentro[0]].0)
    };
    let texto_corto = |t: &str| {
        let t = t.trim();
        !t.is_empty() && t.split_whitespace().count() <= 9 && t.chars().count() <= 80
    };
    // Movimientos: (caja, origen) donde origen es párrafo o celda.
    enum Origen {
        // índice, alto a reservar, cuadros-flecha anclados en su
        // posición del PDF (v0.74, R68: cadena de rótulos).
        Parrafo(usize, f32, Vec<Bloque>),
        Celda(usize, bool, usize, usize), // bloque, es_encabezado, fila, celda
        // (v0.77, R82) Cuadro de texto ya creado cuyo texto cae
        // dentro de una caja elegible vacía: el nombre es de la
        // forma superior que lo contiene, no del cuadro aparte
        // (Secanías salía en un rectángulo suelto junto a su
        // cápsula vacía).
        Cuadro(usize),
    }
    let mut movimientos: Vec<(usize, Origen, ParrafoTexto)> = Vec::new();
    let mut cajas_reclamadas: std::collections::HashSet<usize> = Default::default();
    // Reparte los fragmentos de un texto corto entre las cajas que
    // los contienen: un párrafo/celda puede traer varios nombres
    // en fila («Ana Bruno Carla»), cada uno en su caja. Todos los
    // fragmentos deben caer en una caja elegible, cada caja recibe
    // un grupo consecutivo y las palabras deben casar con las
    // corridas (que se reparten por palabras conservando su
    // estilo: cada nombre puede llevar su color). Abstención si
    // algo no casa.
    // (v0.74, R68) Cadena de rótulos («Ana → Bruno → Carla»):
    // cada nombre vive en su caja y las flechas, que no están en
    // ninguna caja, quedan en el flujo. Sin esto, un solo
    // fragmento-flecha fuera de caja hacía abstenerse a todo el
    // párrafo y las cápsulas salían vacías tapando los nombres
    // (medido con la métrica renderizada R63). Solo en párrafos:
    // en una celda la flecha es el contenido y no se toca.
    let es_flecha = |t: &str| {
        let t = t.trim();
        !t.is_empty() && t.chars().all(|c| c == '→' || c == '↓' || c == '·')
    };
    let repartir = |frags: &[&Fragmento],
                    corridas: &[Corrida],
                    permitir_flechas: bool|
     -> Option<Vec<(usize, Vec<Corrida>)>> {
        if frags.is_empty() {
            return None;
        }
        let mut grupos: Vec<(usize, Vec<&Fragmento>)> = Vec::new();
        for f in frags {
            if permitir_flechas && es_flecha(&f.texto) {
                continue;
            }
            let idx = destino(f.x + f.ancho / 2.0, f.y - f.tamano / 2.0, &[*f])?;
            match grupos.last_mut() {
                Some((u, g)) if *u == idx => g.push(f),
                _ => {
                    if grupos.iter().any(|(u, _)| *u == idx) {
                        return None;
                    }
                    grupos.push((idx, vec![f]));
                }
            }
        }
        // El nombre cabe en su caja: si el texto es más ancho que
        // la caja, no es su nombre (es contenido de una captura
        // que solapa una pieza del dibujo).
        for (idx, g) in &grupos {
            let Some((_, _, _, _, ancho_caja, _, _)) =
                cajas.iter().find(|(i, ..)| i == idx)
            else {
                return None;
            };
            let x0 = g.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
            let x1 = g
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(f32::NEG_INFINITY, f32::max);
            if x1 - x0 > ancho_caja + 4.0 {
                return None;
            }
        }
        // Texto de cada grupo: fragmentos unidos, con espacio solo
        // si el hueco entre ellos es de palabra.
        let textos: Vec<String> = grupos
            .iter()
            .map(|(_, g)| {
                let mut t = String::new();
                for (k, f) in g.iter().enumerate() {
                    if k > 0 {
                        let hueco = f.x - (g[k - 1].x + g[k - 1].ancho);
                        // (v0.75, R70) Nombre letra a letra con
                        // tracking: el hueco entre letras (~0,1×
                        // tamaño) no es espacio de palabra; con
                        // 0,3× salía «E l i a b» y la fila no
                        // casaba con sus corridas, quedando tapada
                        // por sus cápsulas vacías.
                        if hueco > 0.55 * f.tamano {
                            t.push(' ');
                        }
                    }
                    t.push_str(f.texto.trim());
                }
                t
            })
            .collect();
        // Palabras de las corridas, con su estilo.
        let mut palabras: Vec<(String, Corrida)> = Vec::new();
        for c in corridas {
            for p in c.texto.split_whitespace() {
                palabras.push((p.to_string(), c.clone()));
            }
        }
        let mut salida: Vec<(usize, Vec<Corrida>)> = Vec::new();
        let mut pos = 0usize;
        for (k, (idx, _)) in grupos.iter().enumerate() {
            // Las palabras-flecha de las corridas no van a ninguna
            // caja: se saltan al casar (quedan en el flujo, R68).
            while permitir_flechas
                && pos < palabras.len()
                && es_flecha(&palabras[pos].0)
            {
                pos += 1;
            }
            // (v0.75, R70) Casado por compacto: el nº de palabras
            // del grupo se deduce acumulando palabras de las
            // corridas hasta igualar el texto del grupo sin
            // espacios (un nombre compuesto puede venir junto).
            let compacto = |t: &str| -> String {
                t.chars().filter(|c| !c.is_whitespace()).collect()
            };
            let objetivo = compacto(&textos[k]);
            let mut n_pal = 0usize;
            let mut acumulado = String::new();
            while pos + n_pal < palabras.len() && acumulado.len() < objetivo.len() {
                acumulado.push_str(&palabras[pos + n_pal].0);
                n_pal += 1;
            }
            if n_pal == 0 || acumulado != objetivo {
                return None;
            }
            let trozo = &palabras[pos..pos + n_pal];
            let mut cs: Vec<Corrida> = Vec::new();
            for (p, estilo) in trozo {
                match cs.last_mut() {
                    Some(c) if c.negrita == estilo.negrita
                        && c.color == estilo.color
                        && c.tamano == estilo.tamano
                        && c.fuente == estilo.fuente =>
                    {
                        c.texto.push(' ');
                        c.texto.push_str(p);
                    }
                    _ => {
                        let mut c = estilo.clone();
                        c.texto = p.clone();
                        cs.push(c);
                    }
                }
            }
            salida.push((*idx, cs));
            pos += n_pal;
        }
        while permitir_flechas && pos < palabras.len() && es_flecha(&palabras[pos].0) {
            pos += 1;
        }
        if pos != palabras.len() || salida.is_empty() {
            return None;
        }
        Some(salida)
    };
    // Párrafos cortos del flujo.
    for j in 0..bloques.len() {
        let (corridas, estilo, lista, titulo_por_rol, fin, paso) = match &bloques[j].0 {
            Bloque::Parrafo {
                corridas,
                estilo,
                lista,
                titulo_por_rol,
                fin,
                paso_linea_pt,
                ..
            } => (
                corridas.clone(),
                *estilo,
                *lista,
                *titulo_por_rol,
                *fin,
                *paso_linea_pt,
            ),
            _ => continue,
        };
        if titulo_por_rol || lista.is_some() || es_pie_figura(&bloques[j].0) {
            if debug {
                let t: String = corridas.iter().map(|c| c.texto.as_str()).collect();
                if t.split_whitespace().count() >= 2 {
                    eprintln!("[cajas] párrafo saltado rol/lista/pie: {t:?} rol={titulo_por_rol} lista={}", lista.is_some());
                }
            }
            continue;
        }
        let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
        // (v0.74, R68) Una cadena de rótulos supera el texto corto
        // (6 nombres + 5 flechas = 11 palabras): entra si trae ≥2
        // flechas y los nombres siguen siendo cortos en total.
        let n_flechas = texto
            .split_whitespace()
            .filter(|w| w.chars().all(|c| c == '→' || c == '↓' || c == '·'))
            .count();
        let es_cadena = n_flechas >= 2
            && texto.split_whitespace().count() <= 25
            && texto.chars().count() <= 160;
        if !texto_corto(&texto) && !es_cadena {
            continue;
        }
        let frags = match fragmentos_de_parrafo(
            &texto,
            bloques[j].1,
            fin,
            paso,
            fragmentos,
            (0.0, 0.0, 10000.0, 10000.0),
            false,
        ) {
            Some(f) => f,
            None => {
                // (v0.75, R70, unidad de diagrama) Respaldo de la
                // fila de nombres: el emparejado por baselines del
                // párrafo falla cuando su fin no se midió (fila
                // clasificada como título), y la fila quedaba en
                // el flujo tapada por sus cápsulas vacías. Se
                // buscan los fragmentos por identidad: misma
                // baseline, secuencia exacta de palabras del
                // párrafo, única en la página. Si hay dos filas
                // iguales o falta una palabra, abstención.
                let palabras: Vec<&str> = texto.split_whitespace().collect();
                let mut secuencias: Vec<Vec<&Fragmento>> = Vec::new();
                for f0 in fragmentos.iter().filter(|f| {
                    f.texto.trim() == palabras.first().copied().unwrap_or("")
                        && f.angulo == 0.0
                        && !f.vertical
                }) {
                    let mut linea: Vec<&Fragmento> = fragmentos
                        .iter()
                        .filter(|f| {
                            !f.texto.trim().is_empty()
                                && f.angulo == 0.0
                                && !f.vertical
                                && (f.y - f0.y).abs() <= 1.5
                        })
                        .collect();
                    linea.sort_by(|a, b| {
                        a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal)
                    });
                    // La secuencia exacta puede ser un tramo de la
                    // baseline (otros rótulos comparten renglón).
                    if linea.len() >= palabras.len() {
                        for tramo in linea.windows(palabras.len()) {
                            if tramo
                                .iter()
                                .zip(&palabras)
                                .all(|(f, w)| f.texto.trim() == *w)
                            {
                                secuencias.push(tramo.to_vec());
                            }
                        }
                    }
                }
                if secuencias.len() != 1 {
                    if debug && palabras.len() >= 2 {
                        eprintln!(
                            "[cajas] fila sin secuencia única ({}): {texto:?}",
                            secuencias.len()
                        );
                    }
                    continue;
                }
                secuencias.pop().unwrap()
            }
        };
        let Some(grupos) = repartir(&frags, &corridas, es_cadena) else {
            if debug {
                eprintln!("[cajas] párrafo sin reparto: {texto:?} frags={:?}", frags.iter().map(|f| (f.texto.clone(), f.x, f.y)).collect::<Vec<_>>());
            }
            continue;
        };
        if es_cadena && grupos.len() < 2 {
            continue;
        }
        candidatos += grupos.len();
        if debug {
            eprintln!("[cajas] párrafo movido: {texto:?}");
        }
        if grupos.iter().any(|(idx, _)| cajas_reclamadas.contains(idx)) {
            if debug {
                eprintln!("[cajas] abstención caja ocupada: {texto:?}");
            }
            continue;
        }
        // Flechas de la cadena (R68): cada una sale como cuadro
        // anclado en su posición medida del PDF, entre cápsula y
        // cápsula; en el flujo quedarían amontonadas arriba. El
        // contenido no se pierde: solo los nombres viajan a su
        // caja y las flechas a su sitio.
        let cuadros_flecha: Vec<Bloque> = if es_cadena {
            let estilo_flecha = corridas
                .iter()
                .find(|c| {
                    c.texto
                        .split_whitespace()
                        .any(|w| w.chars().all(|ch| ch == '→' || ch == '↓' || ch == '·'))
                })
                .cloned();
            frags
                .iter()
                .filter(|f| es_flecha(&f.texto))
                .map(|f| {
                    let mut corrida = estilo_flecha.clone().unwrap_or_else(|| Corrida {
                        texto: String::new(),
                        negrita: false,
                        cursiva: false,
                        subrayado: false,
                        tachado: false,
                        vert_align: VertAlign::Ninguno,
                        resaltado: None,
                        tamano: f.tamano,
                        fuente: String::new(),
                        color: None,
                        enlace: None,
                        enlace_interno: None,
                        nota_pie: None,
                        campo_formulario: None,
                        lang: None,
                    
                        espaciado_letra_pt: 0.0,
                    });
                    corrida.texto = f.texto.trim().to_string();
                    Bloque::CuadroTexto {
                        x_pt: (f.x - 2.0).max(0.0),
                        y_pt: (f.y - f.tamano).max(0.0),
                        ancho_pt: f.ancho + 8.0,
                        alto_pt: f.tamano * 1.4,
                        parrafos: vec![ParrafoTexto {
                            corridas: vec![corrida],
                            estilo,
                            lista: None,
                            centrado: true,
                        }],
                        borde: None,
                        relleno: None,
                        sobre_foto: false,
                        rotacion_grados: 0.0,
                        ancla_parrafo: false,
                        anclado: true,
                        espacio_antes_pt: 0.0,
                        radio_pt: 0.0,
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        for (idx_caja, cs) in grupos {
            cajas_reclamadas.insert(idx_caja);
            movimientos.push((
                idx_caja,
                Origen::Parrafo(
                    j,
                    if paso > 0.0 {
                        paso
                    } else {
                        corridas.iter().map(|c| c.tamano).fold(0.0f32, f32::max) * 1.2
                    },
                    cuadros_flecha.clone(),
                ),
                ParrafoTexto {
                    corridas: cs,
                    estilo,
                    lista: None,
                    centrado: true,
                },
            ));
        }
    }
    // Celdas cortas de tabla (la rejilla de nombres del diagrama).
    for t in 0..bloques.len() {
        let (encabezado, filas) = match &bloques[t].0 {
            Bloque::Tabla {
                encabezado, filas, ..
            } => (encabezado.clone(), filas.clone()),
            _ => continue,
        };
        // Solo rejillas de diagrama: en una tabla de datos real
        // (o una captura de tabla) las celdas con texto son
        // largas; en la rejilla de nombres casi todas son cortas
        // (nombre o flecha). Sin esta guarda, celdas de capturas
        // que solapan piezas del dibujo se movían a formas.
        let (mut con_texto, mut cortas) = (0usize, 0usize);
        for celda in encabezado.iter().flatten().chain(filas.iter().flatten()) {
            let texto: String = celda
                .lineas
                .iter()
                .flatten()
                .map(|c| c.texto.as_str())
                .collect();
            if texto.trim().is_empty() {
                continue;
            }
            con_texto += 1;
            if texto.split_whitespace().count() <= 5 && texto.chars().count() <= 32 {
                cortas += 1;
            }
        }
        if con_texto == 0 || cortas * 10 < con_texto * 7 {
            continue;
        }
        let mut revisar = |es_enc: bool,
                           fila_idx: usize,
                           celdas: &[crate::documento_logico::Celda],
                           movimientos: &mut Vec<(usize, Origen, ParrafoTexto)>,
                           candidatos: &mut usize,
                           cajas_reclamadas: &mut std::collections::HashSet<usize>| {
            for (c_idx, celda) in celdas.iter().enumerate() {
                let lineas_con_texto: Vec<&Vec<Corrida>> = celda
                    .lineas
                    .iter()
                    .filter(|l| l.iter().any(|c| !c.texto.trim().is_empty()))
                    .collect();
                if lineas_con_texto.len() != 1 {
                    continue;
                }
                let corridas = lineas_con_texto[0].clone();
                let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
                if !texto_corto(&texto) || texto.chars().count() > 32 {
                    continue;
                }
                let base = celda.lineas_y.first().copied().unwrap_or(0.0);
                let (lx0, lx1) = celda.lineas_x.first().copied().unwrap_or((0.0, 0.0));
                // Los fragmentos pueden venir letra a letra: se
                // juntan los de la baseline medida dentro del vano
                // de la línea de la celda y se compara el texto
                // unido sin espacios.
                let mut frags: Vec<&Fragmento> = fragmentos
                    .iter()
                    .filter(|f| {
                        !f.texto.trim().is_empty()
                            && f.angulo == 0.0
                            && !f.vertical
                            && base > 0.0
                            && (f.y - base).abs() <= 1.5
                            && lx1 > lx0
                            && f.x + f.ancho / 2.0 >= lx0 - 2.0
                            && f.x + f.ancho / 2.0 <= lx1 + 2.0
                    })
                    .collect();
                frags.sort_by(|a, b| {
                    a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal)
                });
                let unido: String = frags
                    .iter()
                    .map(|f| f.texto.as_str())
                    .collect::<String>()
                    .split_whitespace()
                    .collect();
                let esperado: String = texto.split_whitespace().collect();
                if frags.is_empty() || unido != esperado {
                    if debug {
                        eprintln!("[cajas] celda {texto:?} no casa: unido {unido:?} base {base:.1} lx {lx0:.0}-{lx1:.0}");
                    }
                    continue;
                }
                let Some(grupos) = repartir(&frags, &corridas, false) else {
                    if debug {
                        eprintln!("[cajas] celda {texto:?} sin caja destino");
                    }
                    continue;
                };
                *candidatos += grupos.len();
                if debug {
                    eprintln!("[cajas] celda movida: {texto:?}");
                }
                if grupos.iter().any(|(idx, _)| cajas_reclamadas.contains(idx)) {
                    if debug {
                        eprintln!("[cajas] abstención caja ocupada (celda): {texto:?}");
                    }
                    continue;
                }
                for (idx_caja, cs) in grupos {
                    cajas_reclamadas.insert(idx_caja);
                    movimientos.push((
                        idx_caja,
                        Origen::Celda(t, es_enc, fila_idx, c_idx),
                        ParrafoTexto {
                            corridas: cs,
                            estilo: Estilo::Normal,
                            lista: None,
                            centrado: true,
                        },
                    ));
                }
            }
        };
        if let Some(enc) = &encabezado {
            revisar(
                true,
                0,
                enc,
                &mut movimientos,
                &mut candidatos,
                &mut cajas_reclamadas,
            );
        }
        for (f_idx, fila) in filas.iter().enumerate() {
            revisar(
                false,
                f_idx,
                fila,
                &mut movimientos,
                &mut candidatos,
                &mut cajas_reclamadas,
            );
        }
    }
    // (v0.77, R82) Cuadros de texto cortos dentro de una caja
    // elegible vacía: su texto pasa a la forma superior que lo
    // contiene y el cuadro desaparece. Guardas: un solo párrafo,
    // texto corto, sin rotación, fragmentos que casan por
    // identidad dentro de la caja del cuadro, y el reparto a
    // cajas elegibles de siempre (abstención si no casa o la
    // caja ya está reclamada).
    for j in 0..bloques.len() {
        let (cx, cy, cancho, calto, parrafos) = match &bloques[j].0 {
            Bloque::CuadroTexto {
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                parrafos,
                rotacion_grados,
                ancla_parrafo,
                ..
            } if *rotacion_grados == 0.0 && parrafos.len() == 1 => {
                let _ = ancla_parrafo;
                (*x_pt, *y_pt, *ancho_pt, *alto_pt, parrafos.clone())
            }
            _ => continue,
        };
        let corridas = parrafos[0].corridas.clone();
        if parrafos[0].lista.is_some() {
            continue;
        }
        let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
        if debug {
            eprintln!("[cajas] cuadro candidato: {texto:?} en {cx:.0},{cy:.0} {cancho:.0}x{calto:.0}");
        }
        if !texto_corto(&texto) {
            continue;
        }
        let mut frags: Vec<&Fragmento> = fragmentos
            .iter()
            .filter(|f| {
                !f.texto.trim().is_empty()
                    && f.angulo == 0.0
                    && !f.vertical
                    && f.x + f.ancho / 2.0 >= cx - 2.0
                    && f.x + f.ancho / 2.0 <= cx + cancho + 2.0
                    && f.y - f.tamano / 2.0 >= cy - 2.0
                    && f.y - f.tamano / 2.0 <= cy + calto + 2.0
            })
            .collect();
        frags.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
        let unido: String = frags
            .iter()
            .map(|f| f.texto.as_str())
            .collect::<String>()
            .split_whitespace()
            .collect();
        let esperado: String = texto.split_whitespace().collect();
        if frags.is_empty() || unido != esperado {
            // Respaldo por identidad (cuadro anclado a párrafo:
            // su x/y ya son desplazamientos, no la caja del PDF):
            // fragmentos con el texto exacto cuyo centro cae en
            // una caja elegible; único o abstención.
            let mut hallados: Vec<Vec<&Fragmento>> = Vec::new();
            for f0 in fragmentos.iter().filter(|f| {
                f.texto.split_whitespace().collect::<String>() == esperado
                    && f.angulo == 0.0
                    && !f.vertical
            }) {
                if destino(f0.x + f0.ancho / 2.0, f0.y - f0.tamano / 2.0, &[f0]).is_some() {
                    hallados.push(vec![f0]);
                }
            }
            if hallados.len() != 1 {
                continue;
            }
            frags = hallados.pop().unwrap();
        }
        let Some(grupos) = repartir(&frags, &corridas, false) else {
            continue;
        };
        if grupos.len() != 1
            || grupos.iter().any(|(idx, _)| cajas_reclamadas.contains(idx))
        {
            continue;
        }
        candidatos += 1;
        if debug {
            eprintln!("[cajas] cuadro movido a su cápsula: {texto:?}");
        }
        for (idx_caja, cs) in grupos {
            cajas_reclamadas.insert(idx_caja);
            movimientos.push((
                idx_caja,
                Origen::Cuadro(j),
                ParrafoTexto {
                    corridas: cs,
                    estilo: parrafos[0].estilo,
                    lista: None,
                    centrado: true,
                },
            ));
        }
    }
    // (v0.77, R82) Forma pequeña con texto contenida en una
    // cápsula vacía mayor: el nombre es de la forma superior
    // que lo contiene (Secanías salía en un rectángulo suelto
    // tapado por su cápsula vacía, capa superior). Su texto
    // pasa a la cápsula y la forma pequeña desaparece.
    for j in 0..bloques.len() {
        let (fx, fy, fancho, falto, parrafos) = match &bloques[j].0 {
            Bloque::Forma {
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                texto_dentro,
                ..
            } if texto_dentro.len() == 1 => {
                (*x_pt, *y_pt, *ancho_pt, *alto_pt, texto_dentro.clone())
            }
            _ => continue,
        };
        let corridas = parrafos[0].corridas.clone();
        let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
        if !texto_corto(&texto) || parrafos[0].lista.is_some() {
            continue;
        }
        // Fragmentos por identidad dentro de la forma pequeña.
        let mut frags: Vec<&Fragmento> = fragmentos
            .iter()
            .filter(|f| {
                !f.texto.trim().is_empty()
                    && f.angulo == 0.0
                    && !f.vertical
                    && f.x + f.ancho / 2.0 >= fx - 2.0
                    && f.x + f.ancho / 2.0 <= fx + fancho + 2.0
                    && f.y - f.tamano / 2.0 >= fy - 2.0
                    && f.y - f.tamano / 2.0 <= fy + falto + 2.0
            })
            .collect();
        frags.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
        let unido: String = frags
            .iter()
            .map(|f| f.texto.as_str())
            .collect::<String>()
            .split_whitespace()
            .collect();
        let esperado: String = texto.split_whitespace().collect();
        if frags.is_empty() || unido != esperado {
            continue;
        }
        let Some(grupos) = repartir(&frags, &corridas, false) else {
            continue;
        };
        if grupos.len() != 1
            || grupos[0].0 == j
            || grupos.iter().any(|(idx, _)| cajas_reclamadas.contains(idx))
        {
            continue;
        }
        // Guarda anti-anillo: la forma pequeña debe ser
        // estrictamente más baja que la cápsula destino y no un
        // anillo de doble contorno (el borde grueso de David/
        // Jesús lleva el nombre dentro y NO se mueve: es el
        // resaltado, no un rectángulo suelto).
        let Some((_, _, _, _, caja_ancho, caja_alto, _)) =
            cajas.iter().find(|(i, ..)| *i == grupos[0].0)
        else {
            continue;
        };
        let es_anillo = match &bloques[j].0 {
            Bloque::Forma { polilineas, .. } => polilineas.len() >= 2,
            _ => false,
        };
        if es_anillo || fancho > caja_ancho + 2.0 || falto > caja_alto - 4.0 {
            continue;
        }
        candidatos += 1;
        if debug {
            eprintln!("[cajas] forma con texto movida a su cápsula: {texto:?}");
        }
        for (idx_caja, cs) in grupos {
            cajas_reclamadas.insert(idx_caja);
            movimientos.push((
                idx_caja,
                Origen::Cuadro(j),
                ParrafoTexto {
                    corridas: cs,
                    estilo: parrafos[0].estilo,
                    lista: None,
                    centrado: true,
                },
            ));
        }
    }
    if debug {
        eprintln!(
            "[cajas] cajas elegibles: {}, candidatos dentro de caja: {candidatos}, movidos: {}",
            cajas.len(),
            movimientos.len()
        );
    }
    if movimientos.is_empty() {
        return 0;
    }
    let n = movimientos.len();
    let mut parrafos_reservar: Vec<(usize, f32, Vec<Bloque>)> = Vec::new();
    let mut cuadros_borrar: Vec<usize> = Vec::new();
    for (idx_caja, origen, par) in movimientos {
        if let Bloque::Forma {
            texto_dentro,
            anclado,
            ancla_parrafo,
            ..
        } = &mut bloques[idx_caja].0
        {
            texto_dentro.push(par);
            // La caja con su nombre va anclada absoluta de página
            // en sus coordenadas del PDF, como una diapositiva:
            // anclada a su párrafo portador, el dy se mide desde
            // la racha y los portadores del flujo comprimido
            // juntaban las filas del diagrama hasta encimarlas.
            // Con el salto tras página de diagrama, el portador
            // cae en su página y la posición absoluta es la del
            // PDF.
            *anclado = true;
            *ancla_parrafo = false;
        }
        match origen {
            Origen::Cuadro(j) => cuadros_borrar.push(j),
            Origen::Parrafo(j, alto, flechas) => {
                if !parrafos_reservar.iter().any(|(u, _, _)| *u == j) {
                    parrafos_reservar.push((j, alto, flechas));
                }
            }
            Origen::Celda(t, es_enc, f_idx, c_idx) => {
                if let Bloque::Tabla {
                    encabezado, filas, ..
                } = &mut bloques[t].0
                {
                    let celda = if es_enc {
                        encabezado.as_mut().and_then(|e| e.get_mut(c_idx))
                    } else {
                        filas.get_mut(f_idx).and_then(|f| f.get_mut(c_idx))
                    };
                    if let Some(celda) = celda {
                        // La celda queda vacía pero conserva la
                        // altura de su línea (corrida vacía con el
                        // tamaño original): la rejilla sigue
                        // ocupando en el flujo lo que el diagrama
                        // ocupa en el PDF, y los portadores de las
                        // formas ancladas no se adelantan a la
                        // sección siguiente.
                        let mut vacia = celda
                            .lineas
                            .iter()
                            .flatten()
                            .next()
                            .cloned()
                            .unwrap_or_else(|| Corrida {
                                texto: String::new(),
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
                            });
                        vacia.texto = String::new();
                        celda.lineas = vec![vec![vacia]];
                        celda.sombreado = None;
                    }
                }
            }
        }
    }
    // El párrafo de origen se sustituye por un espaciador de su
    // altura: el nombre ya vive en su caja, pero el flujo debe
    // seguir ocupando lo que el diagrama ocupa en el PDF.
    for (j, alto, cuadros_flecha) in parrafos_reservar {
        bloques[j].0 = Bloque::Espaciador { alto_pt: alto };
        // Cadena (R68): las flechas van ancladas en su posición
        // del PDF, como cuadros de la misma página.
        for cuadro in cuadros_flecha {
            let y = match &cuadro {
                Bloque::CuadroTexto { y_pt, .. } => *y_pt,
                _ => 0.0,
            };
            bloques.push((cuadro, y));
        }
    }
    // (v0.77, R82) Los cuadros cuyo texto pasó a su cápsula se
    // borran al final (los índices de arriba ya se aplicaron).
    cuadros_borrar.sort_unstable();
    cuadros_borrar.dedup();
    for j in cuadros_borrar.into_iter().rev() {
        bloques.remove(j);
    }
    n
}


/// (v0.77, R81) Rótulos de una lámina de diagrama anclados en su
/// coordenada: qué pasa — en una página de diagrama todo va
/// anclado a la página (R76) menos los rótulos que quedaron como
/// párrafos de flujo (flechas ↓ sueltas, «legal»/«PARIENTES» y la
/// línea de fuentes de la última lámina), que al repaginar caían
/// cientos de puntos fuera de sitio o tapados; por qué importa —
/// la lámina es geometría de página, no prosa: un rótulo de una
/// línea en una página de diagrama es un cuadro anclado en su
/// posición medida, dentro del modelo (VERA y el reporte lo
/// ven), una sola vez. Guardas anti-prosa/tablas: solo con la
/// señal de diagrama ya medida (≤12 párrafos, cajas con nombre;
/// una página de prosa o de tablas del pesado no entra), la
/// cabecera de la lámina (los dos primeros párrafos de texto:
/// etiqueta y título) se queda en el flujo, y el rótulo debe ser
/// de una línea, sin lista ni pie, con fragmentos que casan.
/// Devuelve cuántos rótulos se anclaron.
pub(crate) fn anclar_rotulos_diagrama(
    bloques: &mut Vec<(Bloque, f32)>,
    fragmentos: &[Fragmento],
    es_diagrama: bool,
) -> usize {
    if !es_diagrama {
        return 0;
    }
    let debug = std::env::var_os("NWISH_DEBUG_CAJAS").is_some();
    let mut texto_vistos = 0usize;
    let mut anclados = 0usize;
    for j in 0..bloques.len() {
        let (corridas, estilo, lista, centrado, titulo_por_rol, fin, paso) =
            match &bloques[j].0 {
                Bloque::Parrafo {
                    corridas,
                    estilo,
                    lista,
                    centrado,
                    titulo_por_rol,
                    fin,
                    paso_linea_pt,
                    ..
                } => (
                    corridas.clone(),
                    *estilo,
                    *lista,
                    *centrado,
                    *titulo_por_rol,
                    *fin,
                    *paso_linea_pt,
                ),
                _ => continue,
            };
        let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
        if texto.trim().is_empty() {
            continue;
        }
        texto_vistos += 1;
        // Cabecera de la lámina (etiqueta + título): en el flujo.
        if texto_vistos <= 2 {
            continue;
        }
        if titulo_por_rol || lista.is_some() || es_pie_figura(&bloques[j].0) {
            continue;
        }
        let palabras = texto.split_whitespace().count();
        if palabras == 0 || palabras > 25 || texto.chars().count() > 220 {
            continue;
        }
        // Una sola línea: el fin medido no pasa de un paso.
        let y_base = bloques[j].1;
        if fin.0 > 0.0 && paso > 0.0 && fin.0 - y_base > paso * 1.5 {
            continue;
        }
        let frags = match fragmentos_de_parrafo(
            &texto,
            y_base,
            fin,
            paso,
            fragmentos,
            (0.0, 0.0, 10000.0, 10000.0),
            false,
        ) {
            Some(f) => f,
            None => {
                // Identidad por baseline: fragmentos de la misma
                // base cuyo texto unido casa con el párrafo.
                let mut linea: Vec<&Fragmento> = fragmentos
                    .iter()
                    .filter(|f| {
                        !f.texto.trim().is_empty()
                            && f.angulo == 0.0
                            && !f.vertical
                            && (f.y - y_base).abs() <= 1.5
                    })
                    .collect();
                linea.sort_by(|a, b| {
                    a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal)
                });
                let unido: String = linea
                    .iter()
                    .map(|f| f.texto.as_str())
                    .collect::<String>()
                    .split_whitespace()
                    .collect();
                let esperado: String = texto.split_whitespace().collect();
                if linea.is_empty() || unido != esperado {
                    if debug {
                        eprintln!("[diagrama] rótulo sin fragmentos que casen: {texto:?}");
                    }
                    continue;
                }
                linea
            }
        };
        let x0 = frags.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
        let x1 = frags
            .iter()
            .map(|f| f.x + f.ancho)
            .fold(f32::NEG_INFINITY, f32::max);
        let y0 = frags
            .iter()
            .map(|f| f.y - f.tamano)
            .fold(f32::INFINITY, f32::min);
        let tam_max = frags.iter().map(|f| f.tamano).fold(0.0f32, f32::max);
        if !x0.is_finite() || x1 <= x0 || tam_max <= 0.0 {
            continue;
        }
        if debug {
            eprintln!("[diagrama] rótulo anclado: {texto:?} en {x0:.0},{y0:.0}");
        }
        bloques[j].0 = Bloque::CuadroTexto {
            x_pt: (x0 - 2.0).max(0.0),
            y_pt: y0.max(0.0),
            ancho_pt: (x1 - x0) + 4.0,
            alto_pt: tam_max * 1.4,
            parrafos: vec![ParrafoTexto {
                corridas,
                estilo,
                lista: None,
                centrado,
            }],
            borde: None,
            relleno: None,
            sobre_foto: false,
            rotacion_grados: 0.0,
            ancla_parrafo: false,
            anclado: true,
            espacio_antes_pt: 0.0,
            radio_pt: 0.0,
        };
        anclados += 1;
    }
    anclados
}

/// (v0.62, R23) Etiquetas de una figura vectorial agrupada: un dibujo
/// de vectores rasterizado a imagen (un racimo denso: el diagrama de
/// flujo de la Figure 3, el radar de la Figure 1) lleva sus rótulos
/// como párrafos sueltos en el flujo. Los párrafos de letra pequeña
/// (≤9 pt) cuyos fragmentos caen dentro de la caja del dibujo se
/// emiten como cuadros de texto anclados sobre la figura, un cuadro
/// por renglón, en su posición medida — no como párrafos sueltos.
/// Un cuadro es siempre su propia racha (ver anclar_a_parrafo): su dy
/// se mide desde su propia y; el bucle v0.53 lo pasa a ancla de
/// párrafo y el pase de anclaje lo convierte a dx/dy. Guardas: el
/// dibujo debe ser grande (≥80×40 pt: un icono de 11 pt no recoge
/// nada); el párrafo no es pie de figura ni título por rol ni ítem
/// de lista, y tiene ≤20 palabras. Los fragmentos se buscan con
/// `fragmentos_de_parrafo` (por bases de renglón, como R12/R14) y se
/// parten por renglón de fragmento, así un párrafo fundido de varias
/// etiquetas se emite como un cuadro por etiqueta. Devuelve cuántos
/// cuadros se crearon. Depuración con NWISH_DEBUG_ETIQUETAS=1.
pub(crate) fn recoger_etiquetas_en_dibujos(
    bloques: &mut Vec<(Bloque, f32)>,
    fragmentos: &[Fragmento],
    config: &Config,
) -> usize {
    let debug = std::env::var("NWISH_DEBUG_ETIQUETAS").is_ok();
    // Índices de los dibujos candidatos (de atrás adelante, para que
    // las inserciones y borrados no muevan los índices pendientes).
    let dibujos: Vec<usize> = bloques
        .iter()
        .enumerate()
        .filter_map(|(i, (b, _))| match b {
            Bloque::Dibujo {
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                ..
            } if *ancho_pt >= 80.0 && *alto_pt >= 40.0 => Some(i),
            _ => None,
        })
        .collect();
    if debug {
        for i in &dibujos {
            if let Bloque::Dibujo {
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                ..
            } = &bloques[*i].0
            {
                eprintln!(
                    "[etiquetas] dibujo {}: caja ({:.1},{:.1}) {:.1}x{:.1}",
                    i, x_pt, y_pt, ancho_pt, alto_pt
                );
            }
        }
    }
    let mut creados = 0usize;
    for &i in dibujos.iter().rev() {
        let (x_pt, y_pt, ancho_pt, alto_pt) = match &bloques[i].0 {
            Bloque::Dibujo {
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                ..
            } => (*x_pt, *y_pt, *ancho_pt, *alto_pt),
            _ => continue,
        };
        // Párrafos recogidos por este dibujo: (índice, cuadros).
        // Sin conjunto de reclamados: los dibujos se procesan de
        // atrás adelante y cada párrafo recogido se borra del flujo
        // al cerrar su dibujo, así que un dibujo anterior ya no lo
        // encuentra (los cuadros insertados no son párrafos).
        let mut recogidos: Vec<(usize, Vec<(Bloque, f32)>)> = Vec::new();
        for j in (i + 1)..bloques.len() {
            let (corridas, estilo, lista, titulo_por_rol, fin, paso_linea_pt) =
                match &bloques[j].0 {
                    Bloque::Parrafo {
                        corridas,
                        estilo,
                        lista,
                        titulo_por_rol,
                        fin,
                        paso_linea_pt,
                        ..
                    } => (
                        corridas,
                        *estilo,
                        *lista,
                        *titulo_por_rol,
                        *fin,
                        *paso_linea_pt,
                    ),
                    _ => continue,
                };
            // (v0.68, R51) Un ítem de lista ya no se excluye: su
            // numeración se conserva en el cuadro (ParrafoTexto
            // lleva `lista` y el escritor emite numPr dentro del
            // txbx), así que atarlo a su figura no pierde el número.
            if titulo_por_rol || es_pie_figura(&bloques[j].0) {
                continue;
            }
            let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
            if palabras_pegadas(&texto).len() > 20 {
                continue;
            }
            // (v0.67, R49) Ventana: la caja del dibujo destino con
            // la misma tolerancia de 4 pt que la comprobación
            // «dentro» de abajo, para no perder una etiqueta cuyo
            // centro cae justo en el borde.
            let Some(frags) = fragmentos_de_parrafo(
                &texto,
                bloques[j].1,
                fin,
                paso_linea_pt,
                fragmentos,
                (x_pt - 4.0, y_pt - 4.0, ancho_pt + 8.0, alto_pt + 8.0),
                lista.is_some(),
            ) else {
                if debug {
                    eprintln!("[etiquetas]   parrafo {} sin fragmentos: {:?}", j, texto);
                }
                continue;
            };
            // Todos los fragmentos dentro de la caja del dibujo
            // (tolerancia 4 pt), de letra pequeña y horizontales.
            let dentro = frags.iter().all(|f| {
                let cx = f.x + f.ancho / 2.0;
                let cy = f.y - f.tamano * 0.4;
                f.angulo == 0.0
                    && !f.vertical
                    && f.tamano <= 9.0
                    && cx >= x_pt - 4.0
                    && cx <= x_pt + ancho_pt + 4.0
                    && cy >= y_pt - 4.0
                    && cy <= y_pt + alto_pt + 4.0
            });
            if !dentro {
                if debug {
                    eprintln!("[etiquetas]   parrafo {} fuera de la caja: {:?}", j, texto);
                }
                continue;
            }
            // Un cuadro por renglón de fragmento (misma base ±1 pt).
            let mut filas: Vec<Vec<&Fragmento>> = Vec::new();
            for f in &frags {
                match filas.last_mut() {
                    Some(fila) if (f.y - fila[0].y).abs() <= 1.0 => fila.push(f),
                    _ => filas.push(vec![f]),
                }
            }
            let mut cuadros: Vec<(Bloque, f32)> = Vec::new();
            for fila in filas {
                let x0 = fila.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
                let x1 = fila
                    .iter()
                    .map(|f| f.x + f.ancho)
                    .fold(f32::NEG_INFINITY, f32::max);
                let tam = fila.iter().map(|f| f.tamano).fold(0.0f32, f32::max);
                let base = fila[0].y;
                // (v0.62, R23b) Las corridas de la etiqueta se unen
                // con espacio donde hay hueco de palabra (misma
                // regla que `corridas` en el flujo): sin él, los
                // fragmentos salían como runs pegados y Word los
                // dibujaba unidos («ExamPapersSlides», P64 del
                // radar). La fila va ordenada por x.
                let mut fila_ordenada: Vec<&Fragmento> = fila.iter().copied().collect();
                fila_ordenada.sort_by(|a, b| {
                    a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal)
                });
                let mut corridas_fila: Vec<Corrida> = Vec::with_capacity(fila_ordenada.len());
                let mut prev: Option<&Fragmento> = None;
                for f in fila_ordenada {
                    let mut texto = f.texto.clone();
                    if let Some(p) = prev {
                        if hueco_entre(p, f) > config.espacio_factor * f.tamano
                            && !p.texto.ends_with(char::is_whitespace)
                            && !texto.starts_with(char::is_whitespace)
                        {
                            texto.insert(0, ' ');
                        }
                    }
                    corridas_fila.push(Corrida {
                        texto,
                        negrita: f.negrita,
                        cursiva: f.cursiva,
                        subrayado: f.subrayado,
                        tachado: f.tachado,
                        vert_align: VertAlign::Ninguno,
                        resaltado: None,
                        tamano: f.tamano,
                        fuente: f.fuente.clone(),
                        color: f.color,
                        enlace: f.enlace.clone(),
                        enlace_interno: f.enlace_interno.clone(),
                        nota_pie: None,
                        campo_formulario: None,
                        lang: None,
                    
                        espaciado_letra_pt: 0.0,
                    });
                    prev = Some(f);
                }
                // (v0.68, R51) Ítem de lista: el marcador («4.») viene
                // en los fragmentos pero lo genera la numeración del
                // cuadro; se retira del texto para no duplicarlo. La
                // lista va solo en el primer cuadro (un número por
                // ítem, aunque ocupe varios renglones).
                let lista_cuadro = if cuadros.is_empty() { lista } else { None };
                if lista_cuadro.is_some() {
                    let mut quitar = 0usize;
                    let texto_fila: String =
                        corridas_fila.iter().map(|c| c.texto.as_str()).collect();
                    let t = texto_fila.trim_start();
                    quitar += texto_fila.len() - t.len();
                    let mut resto = t;
                    if resto.starts_with(|c: char| c.is_ascii_digit()) {
                        resto = resto.trim_start_matches(|c: char| c.is_ascii_digit());
                        if let Some(r) = resto.strip_prefix(['.', ')']) {
                            resto = r;
                        }
                    } else if let Some(r) = resto.strip_prefix(['•', '·', '-', '–']) {
                        resto = r;
                    } else {
                        let mut chars = resto.chars();
                        if let (Some(c), Some(d)) = (chars.next(), chars.next()) {
                            if c.is_alphabetic() && (d == '.' || d == ')') {
                                resto = chars.as_str();
                            }
                        }
                    }
                    quitar += t.len() - resto.len();
                    quitar += resto.len() - resto.trim_start().len();
                    for c in corridas_fila.iter_mut() {
                        if quitar == 0 {
                            break;
                        }
                        let n = quitar.min(c.texto.len());
                        c.texto.drain(..n);
                        quitar -= n;
                    }
                    corridas_fila.retain(|c| !c.texto.is_empty());
                }
                let cuadro = Bloque::CuadroTexto {
                    x_pt: x0,
                    y_pt: base - tam,
                    ancho_pt: (x1 - x0).max(10.0),
                    alto_pt: tam * 1.25,
                    parrafos: vec![ParrafoTexto {
                        corridas: corridas_fila,
                        estilo,
                        lista: lista_cuadro,
                        centrado: false,
                    }],
                    borde: None,
                    relleno: None,
                    sobre_foto: true,
                    rotacion_grados: 0.0,
                    // (v0.53) Ancla absoluta por defecto; el bucle
                    // v0.53 la pasa a párrafo y el pase de anclaje
                    // la convierte a dx/dy.
                    ancla_parrafo: false,
                    anclado: true,
                    espacio_antes_pt: 0.0,
                    radio_pt: 0.0,
                };
                let y_cuadro = base - tam;
                cuadros.push((cuadro, y_cuadro));
            }
            if debug {
                eprintln!(
                    "[etiquetas]   parrafo {} -> {} cuadro(s): {:?}",
                    j,
                    cuadros.len(),
                    texto
                );
            }
            recogidos.push((j, cuadros));
        }
        // Borrar los párrafos recogidos (de atrás adelante) y luego
        // insertar los cuadros tras el dibujo, en orden de renglón.
        let mut a_borrar: Vec<usize> = recogidos.iter().map(|(j, _)| *j).collect();
        a_borrar.sort_unstable();
        a_borrar.dedup();
        for j in a_borrar.into_iter().rev() {
            bloques.remove(j);
        }
        let mut insercion = i + 1;
        for (_, cuadros) in recogidos {
            for (cuadro, y) in cuadros {
                bloques.insert(insercion, (cuadro, y));
                insercion += 1;
                creados += 1;
            }
        }
    }
    creados
}

pub(crate) fn anclar_a_parrafo(
    bloques: &mut Vec<(Bloque, f32)>,
    margenes: (f32, f32, f32, f32),
    ancho_pagina: f32,
    cajas_texto: Option<&[(f32, f32, f32, f32)]>,
    // (v0.76, R76) Lámina de diagrama: los objetos relativos se
    // quedan en coordenadas de página (ancla page), reservando
    // igualmente su altura en el flujo con el espaciador.
    pagina_diagrama: bool,
) -> (usize, usize, usize) {
    fn es_portador(b: &Bloque) -> bool {
        matches!(
            b,
            Bloque::Forma { anclado: true, .. }
                | Bloque::Dibujo { anclado: true, .. }
                | Bloque::ImagenAnclada { .. }
                | Bloque::CuadroTexto { anclado: true, .. }
        )
    }
    // (v0.59, R7) Una forma o cuadro ya puesto en línea sigue
    // siendo «forma» a efectos de abrir la página: la racha que
    // sigue a una racha en línea también abre la página.
    fn es_portador_o_en_linea(b: &Bloque) -> bool {
        es_portador(b)
            || matches!(
                b,
                Bloque::Forma { anclado: false, .. }
                    | Bloque::Dibujo { anclado: false, .. }
                    | Bloque::CuadroTexto { anclado: false, .. }
            )
    }
    fn es_relativa(b: &Bloque) -> bool {
        match b {
            Bloque::Forma { ancla_parrafo, .. } => *ancla_parrafo,
            Bloque::ImagenAnclada { ancla_parrafo, .. } => *ancla_parrafo,
            // (v0.54, REGLA 2) El dibujo agrupado anclado a su
            // párrafo también es relativo: su dy se mide desde la
            // parte superior de su racha, como las fotos.
            Bloque::Dibujo { ancla_parrafo, .. } => *ancla_parrafo,
            // (v0.53) El cuadro de texto también es relativo a su
            // portador: su dy se mide desde su propia racha (ver
            // abajo: un cuadro es siempre su propia racha).
            Bloque::CuadroTexto { ancla_parrafo, .. } => *ancla_parrafo,
            _ => false,
        }
    }
    fn pie_foto(b: &Bloque) -> Option<f32> {
        match b {
            Bloque::ImagenAnclada {
                ancla_parrafo: true,
                y_pt,
                alto_pt,
                ..
            } => Some(*y_pt + *alto_pt),
            // (v0.53) Una forma relativa que no es fondo y un cuadro
            // de texto relativo también ocupan altura en el flujo: el
            // bloque siguiente no debe fluir sobre ellos (el demo: el
            // párrafo tras el cuadro se encimaba con él). Un fondo
            // detrás (detras: true) no reserva: el texto fluye sobre
            // él por diseño. (v0.79, R98) Salvo si el fondo lleva su
            // texto DENTRO: entonces ese texto salió del flujo y el
            // panel sí ocupa sitio; sin reserva, el bloque siguiente
            // fluía debajo y el panel lo tapaba (encabezado tapado
            // por la caja de conclusión). Fondo vacío sigue sin
            // reservar.
            Bloque::Forma {
                ancla_parrafo: true,
                detras,
                texto_dentro,
                y_pt,
                alto_pt,
                ..
            } if !*detras || !texto_dentro.is_empty() => Some(*y_pt + *alto_pt),
            // (v0.54, REGLA 2) Un dibujo agrupado relativo también
            // ocupa altura en el flujo (va delante, sin `detras`):
            // el bloque siguiente no debe fluir sobre él.
            Bloque::Dibujo {
                ancla_parrafo: true,
                y_pt,
                alto_pt,
                ..
            } => Some(*y_pt + *alto_pt),
            Bloque::CuadroTexto {
                ancla_parrafo: true,
                y_pt,
                alto_pt,
                ..
            } => Some(*y_pt + *alto_pt),
            _ => None,
        }
    }
    let x_margen = margenes.3;
    // (v0.47, WA) Fondos que se re-anclan a su pie (ver el
    // comentario de la función): se detectan ANTES de convertir
    // las anclas, con las coordenadas del PDF todavía intactas
    // (el bucle principal ya escribe dx/dy), y se aplican
    // DESPUÉS: mover el bloque no cambia los huecos que el bucle
    // ya reservó para las fotos.
    let pares = if pagina_diagrama {
        Vec::new()
    } else {
        detectar_fondos_a_su_pie(bloques, margenes, ancho_pagina, cajas_texto)
    };
    let mut convertidas = 0usize;
    let mut espaciadores = 0usize;
    let mut i = 0usize;
    while i < bloques.len() {
        if !es_portador(&bloques[i].0) {
            i += 1;
            continue;
        }
        // Racha de portadores consecutivos (el escritor los fusiona
        // en un solo párrafo portador).
        let mut j = i;
        // (v0.53) Un cuadro de texto es siempre su propia racha: el
        // escritor le da su propio párrafo portador (no lo fusiona con
        // las formas), así que su dy se mide desde su propia y, no
        // desde la parte superior de la racha; si compartiera racha,
        // el dy se contaría dos veces (el cuadro caería el doble de
        // lejos de su portador).
        if matches!(bloques[i].0, Bloque::CuadroTexto { .. }) {
            j = i + 1;
        } else {
            while j < bloques.len()
                && es_portador(&bloques[j].0)
                && !matches!(bloques[j].0, Bloque::CuadroTexto { .. })
            {
                j += 1;
            }
        }
        let y_racha = bloques[i].1;
        // (v0.59, R7) La racha abre la página: ningún bloque de
        // cuerpo la precede en esta página, así que su portador en
        // el flujo está en una página anterior del PDF y Word
        // recortaría las formas ancladas al final de esa página.
        // Sin fotos ancladas en la racha (su anclaje es propio y no
        // se toca), las formas y cuadros salen en línea, en su
        // propio párrafo, sin convertir a dx/dy y sin espaciador:
        // en línea ocupan su sitio en el flujo y siempre se ven.
        let abre_pagina = !bloques[..i].iter().any(|(b, _)| {
            !es_portador_o_en_linea(b) && !matches!(b, Bloque::Espaciador { .. })
        });
        let sin_fotos =
            !(i..j).any(|k| matches!(bloques[k].0, Bloque::ImagenAnclada { .. }));
        // (v0.59, R7b) Un fondo (detras) que cubre texto de cuerpo
        // que sigue en la página es un panel, no una figura suelta:
        // el texto fluye sobre él por diseño y la v0.47 lo re-ancla
        // a su pie; ponerlo en línea lo sacaría del fondo y rompería
        // ese mecanismo. Solo se pone en línea la racha cuando
        // ningún fondo de la racha cubre un párrafo posterior.
        // Lo mismo vale para una tabla que empieza a la altura del
        // fondo o por encima de su borde inferior (v0.48, W1): la
        // banda es el fondo de su pie, que vive dentro de la tabla,
        // y el flujo de la tabla no respeta el dy medido del PDF.
        let sin_fondos_con_texto = !(i..j).any(|k| {
            if let Bloque::Forma {
                detras: true,
                y_pt,
                alto_pt,
                ..
            } = &bloques[k].0
            {
                let (y0, y1) = (*y_pt, *y_pt + *alto_pt);
                bloques.iter().skip(j).any(|(b, y)| {
                    (matches!(b, Bloque::Parrafo { .. }) && *y >= y0 && *y <= y1)
                        || (matches!(b, Bloque::Tabla { .. }) && *y <= y1)
                })
            } else {
                false
            }
        });
        // (v0.59, R7c) Solo se pone en línea la racha si el flujo ya
        // reservaría su altura: el bloque siguiente es su pie o
        // empieza a la altura del pie de la racha o más abajo (la
        // misma condición del espaciador de abajo). Anclada, la forma
        // flota y el texto de al lado fluye junto a ella sin reservar
        // nada; en línea, la forma ocupa su altura completa en el
        // flujo y empuja ese texto hacia abajo (Cosmos +12 pp en
        // WordCraft y +9 en LibreOffice; primaria +7 en LibreOffice).
        // Si el bloque siguiente va al lado (su y cae dentro de la
        // altura de la racha), la racha conserva su ancla.
        let pie_racha = (i..j)
            .filter_map(|k| pie_foto(&bloques[k].0))
            .fold(None, |a: Option<f32>, p| Some(a.map_or(p, |x: f32| x.max(p))));
        let reservaria_hueco = match pie_racha {
            Some(pie) => {
                j < bloques.len() && (es_pie_figura(&bloques[j].0) || bloques[j].1 >= pie)
            }
            None => false,
        };
        // (v0.77, R88) Figura alta en banda propia: qué pasa —
        // una racha de formas que ocupa su banda (el bloque
        // siguiente va debajo de su pie) anclada a párrafo flota
        // desde un portador que puede quedar al final de la
        // página anterior al repaginar, y la forma cae fuera de
        // la hoja o cortada (demo: elipse y línea fuera); por qué
        // importa — en línea la forma reserva su sitio en el
        // flujo y pagina con el texto, como una imagen. Guarda:
        // sin fotos, sin fondos con texto encima, el flujo ya
        // reservaría su altura y la racha mide ≥60 pt de alto
        // (una figura, no un adorno suelto).
        // Un fondo (detras) sin texto encima también es figura:
        // sin_fondos_con_texto ya garantiza que nada fluye sobre él.
        // Guarda medida en el pesado: sin ella, figuras de
        // artículo en banda propia pasaban a línea y el documento
        // crecía 43→46 pp. Solo figuras ANCHAS (≥80 pt cada una:
        // la figura ocupa la banda, no es un adorno de columna).
        let figura_alta = pie_racha.map(|pie| pie - y_racha >= 60.0).unwrap_or(false)
            && !(i..j).any(|k| matches!(bloques[k].0, Bloque::Dibujo { .. }))
            && (i..j).all(|k| match &bloques[k].0 {
                Bloque::Forma { ancho_pt, .. } | Bloque::CuadroTexto { ancho_pt, .. } => {
                    *ancho_pt >= 80.0
                }
                _ => false,
            });
        if (abre_pagina || figura_alta)
            && sin_fotos
            && sin_fondos_con_texto
            && reservaria_hueco
            && !pagina_diagrama
        {
            let mut pie_previo: Option<f32> = None;
            for k in i..j {
                let y_k = bloques[k].1;
                let hueco = pie_previo.map(|pie| (y_k - pie).max(0.0)).unwrap_or(0.0);
                match &mut bloques[k].0 {
                    Bloque::Forma {
                        anclado,
                        espacio_antes_pt,
                        ..
                    }
                    | Bloque::Dibujo {
                        anclado,
                        espacio_antes_pt,
                        ..
                    }
                    | Bloque::CuadroTexto {
                        anclado,
                        espacio_antes_pt,
                        ..
                    } => {
                        *anclado = false;
                        // (v0.79, R104) Igual que en
                        // espaciado_alrededor_imagenes: hueco pequeño
                        // entre formas apiladas en línea ya lo rinde
                        // la caja de línea anterior; pagarlo como
                        // antes lo contaba dos veces.
                        if hueco >= 20.0 && *espacio_antes_pt < hueco {
                            *espacio_antes_pt = hueco;
                        }
                    }
                    _ => {}
                }
                if let Some(pie) = pie_foto(&bloques[k].0) {
                    pie_previo = Some(pie_previo.map_or(pie, |p: f32| p.max(pie)));
                }
                convertidas += 1;
            }
            i = j;
            continue;
        }
        // 1. Convertir las anclas relativas de la racha: dx desde el
        // margen izquierdo, dy desde la parte superior de la racha
        // (la y del primer portador). dy >= 0 por construcción (la
        // racha va en orden de y y el fondo recortado empieza en la
        // primera figura); el tope es una salvaguarda.
        let mut pie_fotos: Option<f32> = None;
        for k in i..j {
            if let Some(pie) = pie_foto(&bloques[k].0) {
                pie_fotos = Some(pie_fotos.map_or(pie, |p: f32| p.max(pie)));
            }
            if !es_relativa(&bloques[k].0) {
                continue;
            }
            if pagina_diagrama {
                // (v0.76, R76) Objeto de diagrama: conserva sus
                // coordenadas absolutas de página y sale con
                // relativeFrom="page" en X e Y. El pie ya se
                // contó arriba para reservar su altura.
                match &mut bloques[k].0 {
                    Bloque::Forma { ancla_parrafo, .. }
                    | Bloque::ImagenAnclada { ancla_parrafo, .. }
                    | Bloque::Dibujo { ancla_parrafo, .. }
                    | Bloque::CuadroTexto { ancla_parrafo, .. } => {
                        *ancla_parrafo = false;
                    }
                    _ => {}
                }
                convertidas += 1;
                continue;
            }
            // (v0.48, W1) Un fondo recortado que es el único portador
            // de su racha y cuyo bloque siguiente es una tabla se
            // ancla a dy=0: su contenido es la primera fila de esa
            // tabla, que el flujo pone justo debajo del párrafo
            // portador (la tabla comprime el hueco que el PDF medía
            // entre el borde original del fondo y su contenido, así
            // que el dy medido en coordenadas PDF dejaría la primera
            // fila fuera de la banda, como el pie 23.5). Solo cuando
            // el recorte es pequeño (más de 0,5 pt y como mucho 12
            // pt, una línea de cuerpo): un fondo cuyo contenido está
            // lejos (dy grande) o en texto fluido conserva su dy
            // medido, que el flujo sí respeta.
            let (dx, dy) = match &bloques[k].0 {
                Bloque::Forma {
                    x_pt,
                    y_pt,
                    detras,
                    ancla_parrafo,
                    ..
                } => {
                    let recorte_pequeno_ante_tabla = *detras
                        && *ancla_parrafo
                        && j - i == 1
                        && *y_pt - bloques[k].1 > 0.5
                        && *y_pt - bloques[k].1 <= 12.0
                        && j < bloques.len()
                        && matches!(bloques[j].0, Bloque::Tabla { .. });
                    let y_origen = if recorte_pequeno_ante_tabla {
                        bloques[k].1
                    } else {
                        *y_pt
                    };
                    (*x_pt - x_margen, y_origen - y_racha)
                }
                Bloque::ImagenAnclada { x_pt, y_pt, .. } => {
                    (*x_pt - x_margen, *y_pt - y_racha)
                }
                // (v0.54, REGLA 2) El dibujo agrupado anclado a su
                // párrafo: dx desde el margen, dy desde la parte
                // superior de la racha, como una foto.
                Bloque::Dibujo { x_pt, y_pt, .. } => {
                    (*x_pt - x_margen, *y_pt - y_racha)
                }
                // (v0.53) El cuadro, en su propia racha, tiene dy=0
                // por construcción (y_racha es su propia y): se dibuja
                // en su portador y el hueco reservado lo baja lo que el
                // PDF mide hasta el bloque siguiente.
                Bloque::CuadroTexto { x_pt, y_pt, .. } => {
                    (*x_pt - x_margen, *y_pt - y_racha)
                }
                _ => continue,
            };
            match &mut bloques[k].0 {
                Bloque::Forma { x_pt, y_pt, .. }
                | Bloque::ImagenAnclada { x_pt, y_pt, .. }
                | Bloque::Dibujo { x_pt, y_pt, .. }
                | Bloque::CuadroTexto { x_pt, y_pt, .. } => {
                    *x_pt = dx;
                    *y_pt = dy.max(0.0);
                }
                _ => {}
            }
            convertidas += 1;
        }
        // 2. Reservar la altura de las fotos relativas, si el bloque
        // siguiente va debajo de ellas (ver el comentario de la
        // función). El hueco se mide hasta ese bloque, con mínimo
        // del alto de las fotos.
        // (v0.94, R147) Fondo vacío en banda propia: qué pasa —
        // una forma rellena sin texto encima, anclada a párrafo
        // como fondo (detras), no reservaba nada (pie_foto la
        // excluye) y su hueco anterior medido nunca se pagaba: la
        // forma salía desplazada hacia arriba, pegada al bloque
        // anterior, y el hueco se compensaba en el antes del
        // párrafo siguiente. Por qué es general: si ningún texto
        // fluye sobre el fondo (sin_fondos_con_texto), el bloque
        // siguiente va debajo de su pie y trae antes medido
        // (≥4 pt), no es el fondo de un panel: es una figura en
        // su banda y reserva como las demás (R114 paga su antes
        // delante del portador).
        let pie_fotos = pie_fotos.or_else(|| {
            if pagina_diagrama || !sin_fondos_con_texto || j >= bloques.len() {
                return None;
            }
            let antes = match &bloques[i].0 {
                Bloque::Forma {
                    ancla_parrafo: true,
                    espacio_antes_pt,
                    ..
                } => *espacio_antes_pt,
                _ => 0.0,
            };
            if antes < 4.0 {
                return None;
            }
            let pie_fondo = (i..j)
                .filter_map(|k| match &bloques[k].0 {
                    Bloque::Forma {
                        ancla_parrafo: true,
                        detras: true,
                        texto_dentro,
                        y_pt,
                        alto_pt,
                        ..
                    // y_pt ya es dy desde la racha (paso 1):
                    // el pie en coordenadas de página es
                    // y_racha + dy + alto.
                    } if texto_dentro.is_empty() => {
                        Some(y_racha + *y_pt + *alto_pt)
                    }
                    _ => None,
                })
                .fold(None, |a: Option<f32>, p| Some(a.map_or(p, |x: f32| x.max(p))))?;
            if bloques[j].1 >= pie_fondo {
                Some(pie_fondo)
            } else {
                None
            }
        });
        if let Some(pie) = pie_fotos {
            if j < bloques.len() {
                let y_siguiente = bloques[j].1;
                let es_pie = es_pie_figura(&bloques[j].0);
                if es_pie || y_siguiente >= pie {
                    let hueco = (y_siguiente - y_racha - 1.0)
                        .max(pie - y_racha - 1.0)
                        .max(0.0);
                    // (v0.83, R114) El «antes» medido de la primera
                    // forma/cuadro de la racha se paga antes del
                    // portador: qué pasa — una forma suelta centrada
                    // nace en línea con su hueco anterior medido
                    // (espacio_antes_pt) y el pase v0.53 la ancla a
                    // párrafo; el escritor ignora ese antes en el
                    // portador y la forma sale pegada al bloque
                    // anterior (óvalo de portada −49 pt: antes=22
                    // medido y nunca pagado). Por qué es general:
                    // el hueco anterior es separación real del PDF
                    // y el espaciador de reserva ya paga desde la
                    // parte alta de la racha hasta el bloque
                    // siguiente; mover `antes` de ese espaciador a
                    // delante del portador deja el flujo neto igual
                    // y baja la forma a su sitio medido. Guardas:
                    // solo con espaciador de reserva (el bloque
                    // siguiente va debajo, no al lado), antes ≥4 pt
                    // y menor que el hueco reservado, y nunca en
                    // lámina de diagrama (allí el ancla es de
                    // página y el portador no coloca nada).
                    let antes_racha = if pagina_diagrama {
                        0.0
                    } else {
                        match &bloques[i].0 {
                            Bloque::Forma {
                                ancla_parrafo: true,
                                espacio_antes_pt,
                                ..
                            }
                            | Bloque::Dibujo {
                                ancla_parrafo: true,
                                espacio_antes_pt,
                                ..
                            }
                            | Bloque::CuadroTexto {
                                ancla_parrafo: true,
                                espacio_antes_pt,
                                ..
                            } => *espacio_antes_pt,
                            _ => 0.0,
                        }
                    };
                    let antes_racha = if antes_racha >= 4.0 && antes_racha < hueco {
                        antes_racha
                    } else {
                        0.0
                    };
                    if antes_racha > 0.0 {
                        bloques.insert(
                            i,
                            (
                                Bloque::Espaciador {
                                    alto_pt: antes_racha,
                                },
                                y_racha,
                            ),
                        );
                        espaciadores += 1;
                        j += 1;
                    }
                    let hueco = hueco - antes_racha;
                    if hueco > 0.5 {
                        let y_esp = y_racha + hueco;
                        bloques.insert(j, (Bloque::Espaciador { alto_pt: hueco }, y_esp));
                        espaciadores += 1;
                        j += 1;
                    }
                    // (v0.84, R117) La reserva y el «antes» del
                    // párrafo siguiente no pagan dos veces: qué
                    // pasa — el espaciador ya paga desde la racha
                    // hasta el bloque siguiente, y su
                    // espacio_antes_pt medido vuelve a pagar parte
                    // de ese hueco (doble paga fuera de columnas,
                    // donde R111 no actúa). Se descuenta el exceso
                    // sobre la distancia medida racha→siguiente,
                    // con suelo 0. Guarda: siguiente debajo de la
                    // racha (no pie de figura al lado).
                    if antes_racha >= 4.0 && y_siguiente >= pie && j < bloques.len() {
                        if let Bloque::Parrafo {
                            espacio_antes_pt, ..
                        } = &mut bloques[j].0
                        {
                            if *espacio_antes_pt > 0.0 {
                                let exceso = 1.0 + hueco + *espacio_antes_pt
                                    - (y_siguiente - y_racha);
                                if exceso > 0.0 {
                                    *espacio_antes_pt =
                                        (*espacio_antes_pt - exceso).max(0.0);
                                }
                            }
                        }
                    }
                }
            }
        }
        i = j;
    }
    // (v0.47, WA) Fondos re-anclados a su pie (ver
    // `detectar_fondos_a_su_pie` y `reanclar_fondos_a_su_pie`).
    let reanclados = reanclar_fondos_a_su_pie(bloques, &pares, x_margen);
    (convertidas, espaciadores, reanclados)
}

/// ¿La franja bajo el fondo de una figura trae texto? (v0.48, W2)
/// Mira solo la franja que la devolución del panel pintaría de azul
/// de nuevo, `[y_desde, y_hasta]` (del borde recortado al borde
/// medido) y dentro del ancho del fondo: cualquier bloque de texto
/// (`Parrafo` que no sea pie de figura, `CuadroTexto`, `Tabla`)
/// cuyo rectángulo solape esa franja bloquea la devolución
/// (REGLA 2). El texto bajo el panel (por debajo de `y_hasta`) no
/// bloquea: ya no cae sobre el azul — medir toda la página por
/// debajo del grupo rechazaba el panel de la Fig 15.4 por un folio
/// y un cuerpo que quedan bajo él. El rango en x de un párrafo se
/// mide por sus sangrías (la lista no guarda x por párrafo); una
/// tabla sin x se toma como solapada (prudente: el recorte sigue
/// valiendo). Los pies no cuentan: el pie del propio fondo es el
/// contenido que lo justifica.
fn zona_bajo_fondo_sin_texto(
    bloques: &[(Bloque, f32)],
    fx0: f32,
    fx1: f32,
    y_desde: f32,
    y_hasta: f32,
    x_margen: f32,
    ancho_texto: f32,
    cajas_texto: Option<&[(f32, f32, f32, f32)]>,
) -> bool {
    // (v0.48, W2) La franja se pregunta a los bloques, que son
    // el texto del Word: un cuerpo que en el PDF va en otra
    // columna puede fluir bajo el panel en el Word (Fig 47.4) y
    // solo el modelo de bloques lo ve — por eso NO se filtra por
    // columna: el cuerpo de la p.203 vive tras un CambioColumnas
    // a 2, pero en el Word fluye bajo el panel izquierdo. Pero
    // un párrafo de una sola línea conserva su x medida (el Word
    // le pone la sangría de su x, no lo refluye): si sus
    // fragmentos medidos caen fuera del ancho del fondo, no está
    // bajo él aunque su párrafo se modele a ancho completo por
    // no traer sangría todavía — el crédito «Fuente:
    // NASA/ESA/ASI.» (x 407–484) bloqueaba así la devolución
    // del panel de la Fig 15.4. Sin cajas (pruebas), vale el
    // modelo de bloques sin más.
    for (b, lista_y) in bloques {
        let (tx0, tx1, ty0, ty1) = match b {
            Bloque::Parrafo {
                sangria_izquierda_pt,
                sangria_derecha_pt,
                fin,
                paso_linea_pt,
                ..
            } => {
                if es_pie_figura(b) {
                    continue;
                }
                let mut x0 = x_margen + sangria_izquierda_pt.unwrap_or(0.0);
                let mut x1 = x_margen + ancho_texto - sangria_derecha_pt.unwrap_or(0.0);
                let y1 = if fin.0 > 0.0 {
                    fin.0 + 0.3 * fin.1
                } else {
                    lista_y + paso_linea_pt.max(10.0)
                };
                // Una sola línea conserva su x: se mide con sus
                // fragmentos (los que comparten su renglón).
                if let Some(cajas) = cajas_texto {
                    let una_linea =
                        fin.0 <= 0.0 || (fin.0 - *lista_y) < paso_linea_pt.max(10.0);
                    if una_linea {
                        let mut fx0r = f32::INFINITY;
                        let mut fx1r = f32::NEG_INFINITY;
                        for (cx0, cx1, cy0, cy1) in cajas {
                            if *cy0 < y1 && *cy1 > *lista_y {
                                fx0r = fx0r.min(*cx0);
                                fx1r = fx1r.max(*cx1);
                            }
                        }
                        if fx0r.is_finite() {
                            x0 = fx0r;
                            x1 = fx1r;
                        }
                    }
                }
                (x0, x1, *lista_y, y1)
            }
            Bloque::CuadroTexto {
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                ..
            } => (*x_pt, *x_pt + *ancho_pt, *y_pt, *y_pt + *alto_pt),
            Bloque::Tabla {
                x_pt,
                anchos_pt,
                medidas_fila,
                ..
            } => {
                let (x0, x1) = match x_pt {
                    Some(x) => (*x, *x + anchos_pt.iter().sum::<f32>()),
                    None => (fx0, fx1),
                };
                let y1 = medidas_fila
                    .last()
                    .map(|(y, _, tam)| y + tam)
                    .unwrap_or(lista_y + 12.0);
                (x0, x1, *lista_y, y1)
            }
            _ => continue,
        };
        if tx0 < fx1 && tx1 > fx0 && ty0 < y_hasta && ty1 > y_desde {
            return false;
        }
    }
    true
}

/// Un fondo y el pie al que se re-ancla (v0.47, WA): la clave
/// geométrica del fondo en coordenadas del PDF (para encontrarlo
/// tras la conversión a dx/dy), su borde superior medido y la y de
/// lista de su pie, más lo que LibreOffice interpone entre el
/// portador y el texto del pie: el espacio-antes del pie y el
/// tamaño de su fuente (para su ascenso de primera línea).
/// (v0.48, W2) `abajo_medida`: el borde inferior medido del fondo
/// antes del recorte al grupo (`rect_original`); el anclaje
/// devuelve el fondo a esa altura cuando la zona bajo el grupo no
/// trae texto (REGLA 2). Sin restaurar, vale fy + alto_pt.
struct FondoPie {
    x_pt: f32,
    ancho_pt: f32,
    alto_pt: f32,
    lista_y: f32,
    fondo_arriba: f32,
    pie_y: f32,
    espacio_antes_pie: f32,
    tam_fuente_pie: f32,
    // (v0.49, W4) Paso de línea medido del pie: el ascenso de su
    // primera línea depende de si el escritor lo emite con
    // interlineado exacto (ver `reanclar_fondos_a_su_pie`).
    paso_linea_pie: f32,
    abajo_medida: f32,
}

/// Detecta los fondos que se re-anclan a su pie (v0.47, WA): un
/// rectángulo sólido anclado a párrafo y detrás del texto es fondo
/// de su pie si el pie es el ÚNICO pie dentro de su tramo vertical
/// (±12 pt), cae dentro de su ancho (el texto del pie va sobre el
/// fondo, no en la otra columna) y el fondo termina en el borde
/// inferior del pie (±12 pt: el pie es su último contenido). Un
/// fondo de grupo con varios pies, o una tarjeta cuyo último
/// contenido no es el pie, no se toca. La búsqueda se corta en un
/// cambio de sección (otra página) y a los 80 bloques.
fn detectar_fondos_a_su_pie(
    bloques: &[(Bloque, f32)],
    margenes: (f32, f32, f32, f32),
    ancho_pagina: f32,
    cajas_texto: Option<&[(f32, f32, f32, f32)]>,
) -> Vec<FondoPie> {
    let x_margen = margenes.3;
    let ancho_texto = (ancho_pagina - margenes.3 - margenes.1).max(100.0);
    let mut pares = Vec::new();
    for (idx, (b, lista_y)) in bloques.iter().enumerate() {
        let (fx, fy, fancho, falto, rect_original) = match b {
            Bloque::Forma {
                forma: crate::pdf_entrada::FormaNativa::Rectangulo,
                anclado: true,
                detras: true,
                ancla_parrafo: true,
                color_relleno: Some(_),
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                rect_original,
                ..
            } => (*x_pt, *y_pt, *ancho_pt, *alto_pt, *rect_original),
            _ => continue,
        };
        // (v0.48, W2) Borde inferior medido antes del recorte
        // (REGLA 2): solo vale el de `rect_original` cuando el
        // fondo es de grupo (abre justo tras un CambioColumnas a
        // 1 columna); en otro caso, o sin caja guardada, el
        // borde recortado sigue siendo el borde.
        let abajo_medida = if idx > 0
            && matches!(&bloques[idx - 1].0, Bloque::CambioColumnas { num: 1, .. })
        {
            rect_original.map(|r| r.3).unwrap_or(fy + falto)
        } else {
            fy + falto
        };
        let mut candidatos: Vec<(f32, f32, f32, f32, f32, usize)> = Vec::new();
        let mut k = idx + 1;
        while k < bloques.len() && k < idx + 81 {
            if matches!(&bloques[k].0, Bloque::CambioSeccion { .. }) {
                break;
            }
            if let Bloque::Parrafo {
                sangria_izquierda_pt,
                sangria_derecha_pt,
                espacio_antes_pt,
                fin,
                paso_linea_pt,
                ..
            } = &bloques[k].0
            {
                if es_pie_figura(&bloques[k].0) {
                    let pie_y = bloques[k].1;
                    if pie_y >= fy - 12.0 && pie_y <= fy + falto + 12.0 {
                        let tx0 = x_margen + sangria_izquierda_pt.unwrap_or(0.0);
                        let tx1 = x_margen + ancho_texto - sangria_derecha_pt.unwrap_or(0.0);
                        if tx0 < fx + fancho && tx1 > fx {
                            let pie_fin = if fin.0 > 0.0 {
                                fin.0 + 0.3 * fin.1
                            } else {
                                pie_y + paso_linea_pt.max(10.0)
                            };
                            let tam_fuente = if fin.1 > 0.0 {
                                fin.1
                            } else {
                                paso_linea_pt.max(10.0) * 0.7
                            };
                            candidatos.push((
                                pie_y,
                                pie_fin,
                                *espacio_antes_pt,
                                tam_fuente,
                                *paso_linea_pt,
                                k,
                            ));
                        }
                    }
                }
            }
            k += 1;
        }
        if candidatos.len() == 1 {
            let (pie_y, pie_fin, espacio_antes_pie, tam_fuente_pie, paso_linea_pie, pie_idx) =
                candidatos[0];
            // (v0.48, W2) Dos aceptaciones, en este orden (REGLA 2):
            // el panel vacío se devuelve a su borde medido cuando
            // el fondo es de figura y la zona bajo el grupo no trae
            // texto (el panel vacío es diseño, no sobra); si no,
            // el fondo termina en su pie con el borde recortado, como
            // en v0.47 (Fig 47.4: con texto debajo, el recorte al
            // contenido sigue valiendo). El «termina en pie» se mide
            // sobre el borde RECORTADO (fy + falto): el borde medido
            // queda lejos del pie justo en los paneles que se
            // devuelven, y medirlo sobre él rechazaría los fondos
            // que v0.47 ya re-anclaba (46 en el Cosmos). El panel
            // solo se devuelve si el borde medido queda POR DEBAJO
            // del recortado (el recorte cortó panel): un fondo cuyo
            // borde ya termina lejos de su pie sin recorte es una
            // tarjeta, no un panel, y no se toca (v0.47: fondo que
            // no termina en pie no se re-ancla).
            let panel_vacio = abajo_medida > pie_fin + 12.0
                && abajo_medida > fy + falto
                && (pie_y - fy) > (pie_fin - pie_y)
                && zona_bajo_fondo_sin_texto(
                    bloques,
                    fx,
                    fx + fancho,
                    fy + falto,
                    abajo_medida,
                    x_margen,
                    ancho_texto,
                    cajas_texto,
                );
            let termina_en_pie = ((fy + falto) - pie_fin).abs() <= 12.0;
            // (v0.49, W4) Tercera aceptación (REGLA C2): el borde
            // recortado cae DENTRO del pie — el panel cortaría su
            // propio pie por la mitad (Fig 38.2, Fig 52.4: el pie
            // unido de varias partes termina mucho más abajo de lo
            // que su `fin` decía antes de unirse). Se acepta y el
            // borde se extiende hasta el final del pie (ver abajo):
            // un fondo re-anclado a su pie cubre su pie entero.
            let corta_pie = fy + falto > pie_y && fy + falto < pie_fin;
            // (v0.48, W2) El interior del panel: si bajo la foto y
            // sobre el pie hay texto que no es el pie (el cuerpo
            // reabierto bajo una foto ancha), el borde superior no
            // es la foto sino el pie — el panel no sube a taparlo
            // (Fig 47.3: sin el recorte a su tramo, el fondo
            // llegaba a la foto y cubría los finales de renglón
            // del cuerpo). La foto lo tapa por arriba, así que el
            // recorte no cambia lo visible sobre ella; solo deja
            // el cuerpo sobre blanco. Sin texto interior, el borde
            // superior medido se conserva (Fig 15.4). Solo miran
            // los bloques ANTES del pie en la lista: en el Word
            // son los únicos que caen a la altura del panel o
            // sobre el pie; el texto que en la lista va después
            // del pie fluye BAJO el pie en el Word, no bajo el
            // panel (Fig 47.4: su cuerpo no recorta el borde
            // superior). El cuerpo de 47.3 va antes del pie (su
            // cola reabierta es la que tapa el panel), así que el
            // rango no se estrecha a «entre foto y pie».
            let interior_con_texto = !zona_bajo_fondo_sin_texto(
                &bloques[..pie_idx],
                fx,
                fx + fancho,
                fy,
                pie_y,
                x_margen,
                ancho_texto,
                cajas_texto,
            );
            let fondo_arriba = if interior_con_texto {
                (pie_y - tam_fuente_pie - 2.0).max(fy)
            } else {
                fy
            };
            if panel_vacio || termina_en_pie || corta_pie {
                pares.push(FondoPie {
                    x_pt: fx,
                    ancho_pt: fancho,
                    alto_pt: falto,
                    lista_y: *lista_y,
                    fondo_arriba,
                    pie_y,
                    espacio_antes_pie,
                    tam_fuente_pie,
                    paso_linea_pie,
                    // (v0.49, W4) REGLA C2: sin devolver el panel,
                    // el borde llega al menos al final del pie.
                    abajo_medida: if panel_vacio {
                        abajo_medida
                    } else {
                        (fy + falto).max(pie_fin)
                    },
                });
            }
        }
    }
    pares
}

/// Aplica los pares de `detectar_fondos_a_su_pie` (v0.47, WA):
/// mueve cada fondo justo antes de su pie y pone su dy a la
/// distancia medida entre el borde superior del fondo y la primera
/// línea del pie, más lo que LibreOffice interpone entre el
/// portador y el texto del pie (el portador de 1 pt, el
/// espacio-antes del pie y el ascenso de su primera línea). El dy
/// puede ser negativo (el fondo empieza por encima del pie):
/// LibreOffice honra el desplazamiento negativo relativo a
/// párrafo al punto (verificado con un docx mínimo) y el escritor
/// lo emite tal cual. El portador rompe el colapso de espacios
/// entre el párrafo anterior y el pie, así que se compensa
/// quitándole al pie lo que se habría fundido (el menor entre su
/// espacio-antes y el espacio-después del párrafo anterior); sin
/// esa compensación el pie bajaría esa cantidad (15.4: 30 pt) y
/// dejaría una franja azul vacía sobre él. Los fondos se
/// encuentran por su clave geométrica (el bucle principal no
/// reordena bloques, solo inserta espaciadores) y se procesan en
/// orden descendente de índice para no desplazar los pendientes;
/// el pie se re-busca por su y en cada paso porque los movimientos
/// desplazan los índices. Devuelve cuántos se re-anclaron.
fn reanclar_fondos_a_su_pie(
    bloques: &mut Vec<(Bloque, f32)>,
    pares: &[FondoPie],
    x_margen: f32,
) -> usize {
    // Índices de los fondos en la lista actual, en orden de lista
    // (igual que los pares detectados).
    let mut pendientes: Vec<(usize, &FondoPie)> = Vec::new();
    let mut j = 0usize;
    for (i, (b, lista_y)) in bloques.iter().enumerate() {
        if j >= pares.len() {
            break;
        }
        if let Bloque::Forma {
            anclado: true,
            detras: true,
            ancla_parrafo: true,
            color_relleno: Some(_),
            x_pt,
            ancho_pt,
            alto_pt,
            ..
        } = b
        {
            let par = &pares[j];
            if (*x_pt + x_margen - par.x_pt).abs() <= 0.01
                && (*ancho_pt - par.ancho_pt).abs() <= 0.01
                && (*alto_pt - par.alto_pt).abs() <= 0.01
                && (*lista_y - par.lista_y).abs() <= 0.01
            {
                pendientes.push((i, par));
                j += 1;
            }
        }
    }
    pendientes.sort_by(|a, b| b.0.cmp(&a.0));
    let mut reanclados = 0usize;
    for (idx_rect, par) in pendientes {
        let Some(off) = bloques
            .iter()
            .skip(idx_rect + 1)
            .position(|(b, y)| es_pie_figura(b) && (*y - par.pie_y).abs() <= 0.01)
        else {
            continue;
        };
        let idx_pie = idx_rect + 1 + off;
        let mut rect = bloques.remove(idx_rect);
        // Tras quitar el fondo, el pie baja un índice: el destino
        // es justo antes de él.
        let destino = idx_pie - 1;
        // (v0.47, WA) El portador rompe el colapso de espacios:
        // sin él, el espacio-después del párrafo anterior y el
        // espacio-antes del pie se fundían en uno solo (el mayor);
        // con el portador entre ambos se suman y el pie baja lo
        // que se habría fundido (15.4: 30 pt). Se compensa
        // quitándole al pie justo esa cantidad — con lo que el pie
        // queda donde estaba y el dy se mide con el espacio-antes
        // ya compensado. Solo si el bloque anterior al destino es
        // un párrafo (un espaciador ya rompía el colapso antes).
        let mut espacio_antes_efectivo = par.espacio_antes_pie;
        if destino > 0 {
            if let Bloque::Parrafo {
                espacio_despues_pt, ..
            } = &bloques[destino - 1].0
            {
                let reduccion = par.espacio_antes_pie.min(*espacio_despues_pt).max(0.0);
                if reduccion > 0.0 {
                    espacio_antes_efectivo = par.espacio_antes_pie - reduccion;
                    if let Bloque::Parrafo {
                        espacio_antes_pt, ..
                    } = &mut bloques[destino].0
                    {
                        *espacio_antes_pt = espacio_antes_efectivo;
                    }
                }
            }
        }
        rect.1 = par.pie_y;
        if let Bloque::Forma {
            y_pt, alto_pt, ..
        } = &mut rect.0
        {
            // (v0.48, W2) Restauración del panel medido (REGLA 2):
            // el fondo vuelve a su altura medida, de su borde
            // superior recortado (la parte cortada arriba queda
            // sobre el CropBox, invisible) a su borde inferior
            // medido; el dy no cambia (el borde superior es el
            // mismo). Sin restaurar, abajo_medida es fy + alto
            // y la altura queda como estaba.
            *alto_pt = par.abajo_medida - par.fondo_arriba;
            // dy medido al pie: la distancia del PDF entre el borde
            // del fondo y la primera línea del pie, MÁS lo que
            // LibreOffice interpone entre el portador y el texto
            // del pie — el portador mide 1 pt (el escritor lo emite
            // con línea exacta de 20 twips), el espacio-antes del
            // pie ya compensado (15.4: 68 − 30 = 38 pt; sin él el
            // fondo quedaba 68 pt por encima del pie) y el ascenso
            // de su primera línea. (v0.49, W4) REGLA D: el ascenso
            // se mide desde la línea base real: con interlineado
            // exacto (misma condición que el escritor, paso ≥ 1,2×
            // fuente), la base cae a (paso − descenso) del borde
            // superior de la caja, no a 0,8× la fuente — con paso
            // 10,3 y fuente 7,2 la base está a 8,5 pt, y el 0,8
            // dejaba la barra 47.3 ~2,7 pt demasiado alta (su borde
            // superior medido a 508,3 pt en vez de 511,1). Sin
            // interlineado exacto (una sola línea, lineRule auto),
            // el ascenso sigue siendo ~0,8× la fuente.
            let ascenso = if par.paso_linea_pie > 0.0
                && par.paso_linea_pie >= 1.2 * par.tam_fuente_pie
            {
                par.paso_linea_pie - 0.25 * par.tam_fuente_pie
            } else {
                0.8 * par.tam_fuente_pie
            };
            *y_pt = par.fondo_arriba - par.pie_y + 1.0 + espacio_antes_efectivo + ascenso;
        }
        bloques.insert(destino, rect);
        reanclados += 1;
    }
    reanclados
}

/// ¿Es este párrafo el pie de una figura ("Figura N.", "Tabla N.",
/// "Gráfico N.")? (v0.37, extraído para reutilizarlo en las figuras
/// ancladas.)
pub(crate) fn es_pie_figura(b: &Bloque) -> bool {
    match b {
        Bloque::Parrafo { corridas, .. } => {
            let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
            let t = texto.trim().to_lowercase();
            t.starts_with("figura ")
                || t.starts_with("tabla ")
                || t.starts_with("gráfico ")
                || t.starts_with("grafico ")
                || t.starts_with("figure ")
                || t.starts_with("table ")
        }
        _ => false,
    }
}

/// Pie de una figura anclada (v0.40): el párrafo "Figura N." /
/// "Tabla N." / ... más cercano por debajo de su borde inferior
/// (entre 12 pt por encima y 60 pt por debajo, la misma ventana que
/// la figura en línea), buscando hacia adelante en la lista: el pie
/// no tiene por qué ser el bloque siguiente (entre medias puede
/// haber otra figura anclada o el texto lateral). `reclamados` marca
/// los pies ya unidos a otra figura. Devuelve el índice del pie.
pub(crate) fn buscar_pie_anclada(
    bloques: &[(Bloque, f32)],
    idx: usize,
    reclamados: &std::collections::HashSet<usize>,
) -> Option<usize> {
    let pie_img = match &bloques[idx].0 {
        Bloque::ImagenAnclada {
            y_pt, alto_pt, ..
        } => *y_pt + *alto_pt,
        _ => return None,
    };
    let mut mejor: Option<(usize, f32)> = None;
    for (j, (b, y)) in bloques.iter().enumerate().skip(idx + 1) {
        if reclamados.contains(&j) || !es_pie_figura(b) {
            continue;
        }
        if *y < pie_img - 12.0 || *y > pie_img + 60.0 {
            continue;
        }
        if mejor.map_or(true, |(_, y0)| *y < y0) {
            mejor = Some((j, *y));
        }
    }
    mejor.map(|(j, _)| j)
}

/// (v0.37) Figura y pie viajan juntos: una imagen seguida
/// inmediatamente (siguiente bloque de la página) por su pie
/// ("Figura N.", "Tabla N.", "Gráfico N.") lleva keepNext para
/// no partirse de él entre páginas (los pies de Fig 18.1/18.2
/// caían al fondo de la página, LO p154). Solo si el pie está
/// justo bajo el pie de la figura (≤60 pt): un pie lejano no es
/// de esta figura. No toca las figuras ya marcadas por
/// recoger_figuras_en_columna (su keepNext ya está puesto).
/// (v0.40) Las figuras ancladas también se unen a su pie, buscando
/// hacia adelante (ver buscar_pie_anclada): su pie no tiene por qué
/// ser el bloque siguiente.
pub(crate) fn unir_figura_con_pie(bloques: &mut [(Bloque, f32)]) -> usize {
    let mut unidas = 0usize;
    for i in 0..bloques.len().saturating_sub(1) {
        let pie_img = match &bloques[i].0 {
            Bloque::Imagen { alto_pt, keep_next, .. } if !*keep_next => {
                bloques[i].1 + *alto_pt
            }
            _ => continue,
        };
        if !es_pie_figura(&bloques[i + 1].0) {
            continue;
        }
        // El pie está justo bajo la figura (su y es su primera
        // baseline, a ~tamaño bajo su parte superior).
        let y_pie = bloques[i + 1].1;
        if y_pie < pie_img - 12.0 || y_pie > pie_img + 60.0 {
            continue;
        }
        if let Bloque::Imagen { keep_next, .. } = &mut bloques[i].0 {
            *keep_next = true;
            unidas += 1;
        }
    }
    // Figuras ancladas: el pie se busca hacia adelante (puede haber
    // otra figura anclada o texto lateral entre medias) y cada pie
    // se reclama una sola vez.
    let mut reclamados: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for i in 0..bloques.len() {
        let sin_unir = matches!(
            &bloques[i].0,
            Bloque::ImagenAnclada { keep_next, .. } if !*keep_next
        );
        if !sin_unir {
            continue;
        }
        if let Some(j) = buscar_pie_anclada(bloques, i, &reclamados) {
            reclamados.insert(j);
            if let Bloque::ImagenAnclada { keep_next, .. } = &mut bloques[i].0 {
                *keep_next = true;
                unidas += 1;
            }
        }
    }
    unidas
}

/// (v0.39) Une las dos mitades de un pie de figura partido por
/// etiquetas o por un cambio de sección: la primera mitad empieza por
/// «Figura N.» / «Tabla N.» / «Gráfico N.» (mismo N que la figura) y
/// no termina en punto; la segunda empieza en minúscula, con el mismo
/// tamaño y estilo. Entre medias solo puede haber párrafos de
/// etiquetas (cortos, con keepNext, pegados a su figura) y cambios de
/// sección. El caso que lo motivó es la Fig 1.2 del Cosmos: el rótulo
/// «Rayos X / Óptico» (2 segmentos) es un ancla que vacía el texto
/// pendiente y el pie salía en dos párrafos ([261]/[263]) con las
/// etiquetas entre medias. Las etiquetas quedan como párrafos propios
/// tras el pie unido, pegadas a su figura. No se toca el ancla del
/// rótulo: sacarla crearía una sección a 3 columnas alrededor del pie
/// (las etiquetas pasarían a ser columnas). Devuelve cuántos pies unió.
pub(crate) fn unir_pie_partido(bloques: &mut Vec<(Bloque, f32)>) -> usize {
    /// Número de pie en «Figura 1.2. ...» (el prefijo y el número).
    fn numero_pie(texto: &str) -> Option<String> {
        let t = texto.trim_start().to_lowercase();
        for pref in [
            "figura ", "tabla ", "gráfico ", "grafico ", "figure ", "table ",
        ] {
            if let Some(resto) = t.strip_prefix(pref) {
                let num: String = resto
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .collect();
                let num = num.trim_matches('.').to_string();
                if num.chars().any(|c| c.is_ascii_digit()) {
                    return Some(num);
                }
                return None;
            }
        }
        None
    }
    fn es_terminal(texto: &str) -> bool {
        texto
            .trim_end()
            .chars()
            .last()
            .map(|c| matches!(c, '.' | '!' | '?' | ':' | ';' | '»' | '"' | '”'))
            .unwrap_or(true)
    }
    fn texto_de(b: &Bloque) -> String {
        match b {
            Bloque::Parrafo { corridas, .. } => {
                corridas.iter().map(|c| c.texto.as_str()).collect()
            }
            _ => String::new(),
        }
    }
    fn tam_max(b: &Bloque) -> f32 {
        match b {
            Bloque::Parrafo { corridas, .. } => {
                corridas.iter().map(|c| c.tamano).fold(0.0f32, f32::max)
            }
            _ => 0.0,
        }
    }
    let mut unidos = 0usize;
    let mut i = 0usize;
    while i < bloques.len() {
        let (es_pie, term1, estilo1, tam1) = match &bloques[i].0 {
            Bloque::Parrafo {
                corridas,
                lista,
                estilo,
                ..
            } if lista.is_none() => {
                let t: String = corridas.iter().map(|c| c.texto.as_str()).collect();
                match numero_pie(&t) {
                    Some(_) => (true, es_terminal(&t), *estilo, tam_max(&bloques[i].0)),
                    None => (false, true, *estilo, 0.0),
                }
            }
            _ => (false, true, Estilo::Normal, 0.0),
        };
        if !es_pie || term1 {
            i += 1;
            continue;
        }
        // Continuación tras solo etiquetas y cambios de sección.
        // (v0.43, punto 2) También tras el pie de OTRA figura: el pie
        // de la Fig 17.1 se partía porque el pie de la Fig 17.2
        // cortaba la búsqueda. Se pasa por encima sin unirlo; la
        // continuación del pie actual puede estar después de él. Solo
        // vale si no hay texto de cuerpo entre medias: eso lo decide
        // el propio bucle (cualquier párrafo que no sea etiqueta,
        // keepNext o pie ajeno lo corta) y la comprobación de
        // continuación de abajo.
        let mut j = i + 1;
        while j < bloques.len() {
            // Tope de búsqueda: la continuación no puede quedar a
            // más de 120 pt por debajo del pie (la misma ventana que
            // la comprobación de abajo).
            if (bloques[j].1 - bloques[i].1).abs() > 120.0 {
                break;
            }
            match &bloques[j].0 {
                Bloque::CambioColumnas { .. } => j += 1,
                Bloque::Parrafo { keep_next, .. } if *keep_next => {
                    if texto_de(&bloques[j].0).trim().len() <= 160 {
                        j += 1;
                    } else {
                        break;
                    }
                }
                Bloque::Parrafo { .. }
                    if numero_pie(&texto_de(&bloques[j].0)).is_some() =>
                {
                    j += 1;
                }
                // (v0.43, Trabajador B) Párrafo que no puede ser la
                // continuación y que además cambia de estilo o de
                // tamaño respecto al pie: es texto de otra columna
                // que se intercala por y (el cuerpo de 10 pt entre
                // las dos mitades del pie de 7 pt de la Fig 47.3).
                // Se pasa por encima; la continuación puede estar
                // después. Si el párrafo tiene el MISMO estilo y
                // tamaño que el pie pero no es continuación (cuerpo
                // de la propia columna entre las mitades), NO se
                // pasa por encima: es el caso de
                // no_une_si_hay_cuerpo_entre_medias y la búsqueda se
                // corta (unir el pie a un párrafo minúsculo lejano
                // sería peor que dejarlo partido).
                Bloque::Parrafo { estilo, .. } => {
                    let mismo_estilo = *estilo == estilo1
                        && (tam_max(&bloques[j].0) - tam1).abs() <= 2.0;
                    if mismo_estilo {
                        // Mismo estilo y tamaño: si es la
                        // continuación, la une el código de abajo;
                        // si no, corta la búsqueda.
                        break;
                    }
                    j += 1;
                }
                _ => break,
            }
        }
        let mut continua = false;
        if j < bloques.len() {
            if let Bloque::Parrafo {
                lista, estilo, ..
            } = &bloques[j].0
            {
                let t2 = texto_de(&bloques[j].0);
                let t2t = t2.trim_start();
                // (v0.43, punto 2) La continuación no puede quedar a
                // más de 120 pt por debajo del pie: sin ese tope, un
                // párrafo minúsculo lejano se uniría al pie.
                let cerca = (bloques[j].1 - bloques[i].1).abs() <= 120.0;
                continua = cerca
                    && lista.is_none()
                    && *estilo == estilo1
                    && numero_pie(&t2).is_none()
                    && t2t
                        .chars()
                        .next()
                        .map(|c| c.is_lowercase())
                        .unwrap_or(false)
                    && (tam_max(&bloques[j].0) - tam1).abs() <= 2.0;
            }
        }
        if !continua {
            i += 1;
            continue;
        }
        let (corridas2, despues2, fin2) = match bloques.remove(j).0 {
            Bloque::Parrafo {
                corridas,
                espacio_despues_pt,
                fin,
                ..
            } => (corridas, espacio_despues_pt, fin),
            _ => unreachable!(),
        };
        if let Bloque::Parrafo {
            corridas,
            espacio_despues_pt,
            fin,
            ..
        } = &mut bloques[i].0
        {
            // Une con un espacio, o pegando tras guion partido.
            if let Some(ult) = corridas.iter_mut().rev().find(|c| !c.texto.is_empty()) {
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
            // El después del pie entero es el de su última parte.
            *espacio_despues_pt = despues2;
            // (v0.49, W4) REGLA C1: el final del pie unido es el
            // final de su última parte. Sin esto, el `fin` seguía
            // siendo el de la primera parte y el anclaje medía el
            // pie corto (Fig 38.2, Fig 52.4: el panel terminaba
            // dentro del pie y cortaba sus últimas líneas).
            *fin = fin2;
        }
        unidos += 1;
        // Sin avanzar i: el pie ya unido puede tener una tercera parte.
    }
    unidos
}

// ---- movido desde src/reconstruccion.rs (v0.41, punto 5) ----
/// Clasificación de una imagen del PDF: fondo o en línea.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaseImagen {
    /// Imagen de fondo (membrete): va al encabezado, detrás del texto.
    Fondo,
    /// Imagen pegada dentro del contenido: va en línea, en su lugar.
    EnLinea,
    /// No se pudo clasificar con seguridad: se trata como en línea y
    /// se anota en el reporte.
    Dudosa,
    /// Fondo de una sola página (v0.42, punto 9): una imagen a sangre
    /// (≥80% de ancho y de alto) con texto encima que NO se repite
    /// en ninguna otra página — el contenido de esa página (la
    /// portada de una imposición partida, la foto de apertura de un
    /// capítulo) —, no un membrete. En el encabezado se repetiría en
    /// cada página de la sección y en LibreOffice no sale en la
    /// primera página de una sección que no es la primera (sale
    /// desplazada a otra página, sola, sin su texto). Va en el
    /// cuerpo, anclada detrás del texto en su posición y tamaño
    /// medidos. Solo la que se repite igual en 2+ páginas es un
    /// fondo común (membrete) y va al encabezado.
    FondoPagina,
}

/// ¿Se solapan los rectángulos (con 1 pt de tolerancia)?
pub(crate) fn se_solapan(
    ax0: f32,
    ay0: f32,
    ax1: f32,
    ay1: f32,
    bx0: f32,
    by0: f32,
    bx1: f32,
    by1: f32,
) -> bool {
    ax0 <= bx1 + 1.0 && bx0 <= ax1 + 1.0 && ay0 <= by1 + 1.0 && by0 <= ay1 + 1.0
}

/// Agrupa imágenes (ordenadas por y) en bandas horizontales: las
/// que se solapan en y van lado a lado en el PDF y comparten un
/// párrafo en el .docx; si no, cada una va sola. Devuelve por banda
/// (y superior, imágenes). Sin esto, dos fotos lado a lado se
/// apilaban en vertical y la página se desbordaba.
/// Alineación horizontal de una imagen o fila de imágenes (v0.18):
/// centrada si su rectángulo está centrado en la página (±8 pt, la
/// misma tolerancia que el centrado de párrafos), a la derecha si su
/// borde derecho toca el borde derecho de la página.
pub(crate) fn alineacion_imagen(
    x0: f32,
    x1: f32,
    ancho_pagina: f32,
) -> crate::modelo::Alineacion {
    let centro = (x0 + x1) / 2.0;
    if (centro - ancho_pagina / 2.0).abs() <= 8.0 {
        crate::modelo::Alineacion::Centro
    } else if x1 >= ancho_pagina - 8.0 {
        crate::modelo::Alineacion::Derecha
    } else {
        crate::modelo::Alineacion::Izquierda
    }
}

pub(crate) fn bandas_imagenes<'a>(
    imgs: &[&'a ImagenExtraida],
) -> Vec<(f32, Vec<&'a ImagenExtraida>)> {
    let mut bandas: Vec<(f32, f32, Vec<&'a ImagenExtraida>)> = Vec::new();
    for img in imgs {
        let y1 = img.y + img.alto_pt;
        match bandas.last_mut() {
            Some((_, ymax, lista)) if img.y <= *ymax + 2.0 => {
                *ymax = ymax.max(y1);
                lista.push(img);
            }
            _ => bandas.push((img.y, y1, vec![img])),
        }
    }
    bandas
        .into_iter()
        .map(|(y0, _, lista)| (y0, lista))
        .collect()
}

/// Bloques de una banda horizontal de imágenes (v0.40): una sola
/// imagen sale en línea; varias que caben en el ancho útil salen
/// como FilaImagenes (un párrafo, como caracteres en una línea);
/// varias que NO caben no se fuerzan en una fila — LibreOffice
/// envolvería la segunda debajo de la primera —: cada una sale como
/// figura independiente anclada en su posición medida, con su pie
/// (ver unir_figura_con_pie). El ancho que ocuparía la fila en Word
/// es la suma de los anchos (cada uno topado al ancho útil, como hace
/// el escritor) más los huecos medidos entre imágenes.
/// (v0.43, Trabajador B) La fila solo sale en línea si su posición
/// medida cabe en su alineación: una fila a la izquierda que empieza
/// 166 pt dentro del margen (la Fig 47.2, en la columna central de
/// una página a 3 columnas) saldría pegada al margen y se montaría
/// sobre la figura de la columna vecina. Si la posición no encaja,
/// las fotos salen ancladas a su párrafo, que sí reproduce su x
/// medida. `x0_util_pt` es el borde izquierdo del ancho útil (el
/// margen izquierdo del documento).
/// Devuelve (bloque, y) por figura: la fila lleva la y de la banda;
/// cada figura anclada, su propia y.
pub(crate) fn bloques_para_banda(
    lista: &[&ImagenExtraida],
    fila: Vec<(usize, f32, f32, Option<String>)>,
    alineacion: crate::modelo::Alineacion,
    ancho_util_pt: f32,
    x0_util_pt: f32,
) -> Vec<(Bloque, f32)> {
    let y0 = lista
        .iter()
        .map(|i| i.y)
        .fold(f32::INFINITY, f32::min);
    if fila.len() == 1 {
        let (medio, ancho_pt, alto_pt, descripcion) = fila.into_iter().next().unwrap();
        return vec![(
            Bloque::Imagen {
                medio,
                ancho_pt,
                alto_pt,
                descripcion,
                alineacion,
                espacio_antes_pt: 0.0,
                sombreado: None,
                sangria_izquierda_pt: None,
                sangria_derecha_pt: None,
                keep_next: false,
            },
            y0,
        )];
    }
    // Ancho que ocuparía la fila en Word: anchos topados al útil más
    // huecos medidos entre imágenes consecutivas (en orden de x).
    let mut ordenadas: Vec<&&ImagenExtraida> = lista.iter().collect();
    ordenadas.sort_by(|a, b| {
        a.x.partial_cmp(&b.x)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut total = 0.0f32;
    let mut x1_prev = f32::NEG_INFINITY;
    for img in &ordenadas {
        if x1_prev.is_finite() {
            total += (img.x - x1_prev).max(0.0);
        }
        total += img.ancho_pt.min(ancho_util_pt).max(0.0);
        x1_prev = img.x + img.ancho_pt;
    }
    if total <= ancho_util_pt {
        // (v0.43, Trabajador B) ¿Cabe la fila en su alineación? Una
        // fila en línea solo puede ir a la izquierda, centrada o a
        // la derecha del ancho útil; si su x medida no encaja en
        // ninguna (p. ej. a la izquierda pero empezando 166 pt
        // dentro del margen), no se fuerza en línea: se sigue al
        // camino de las ancladas, que reproduce su x medida. La
        // tolerancia es la misma que la del centrado (±8 pt).
        let x0_fila = ordenadas
            .iter()
            .map(|i| i.x)
            .fold(f32::INFINITY, f32::min);
        let encaja = match alineacion {
            crate::modelo::Alineacion::Izquierda => (x0_fila - x0_util_pt).abs() <= 8.0,
            crate::modelo::Alineacion::Centro => {
                ((x0_fila + total / 2.0) - (x0_util_pt + ancho_util_pt / 2.0)).abs() <= 8.0
            }
            crate::modelo::Alineacion::Derecha => {
                ((x0_fila + total) - (x0_util_pt + ancho_util_pt)).abs() <= 8.0
            }
            crate::modelo::Alineacion::Justificado => {
                (x0_fila - x0_util_pt).abs() <= 8.0
                    && ((x0_fila + total) - (x0_util_pt + ancho_util_pt)).abs() <= 8.0
            }
        };
        if encaja {
            return vec![(
                Bloque::FilaImagenes {
                    imagenes: fila_con_huecos(lista, fila),
                    alineacion,
                    espacio_antes_pt: 0.0,
                },
                y0,
            )];
        }
    }
    // No cabe: figuras independientes ancladas, en orden de x.
    let mut pares: Vec<(&ImagenExtraida, (usize, f32, f32, Option<String>))> =
        lista.iter().copied().zip(fila.into_iter()).collect();
    pares.sort_by(|a, b| {
        a.0.x
            .partial_cmp(&b.0.x)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    pares
        .into_iter()
        .map(|(img, (medio, ancho_pt, alto_pt, descripcion))| {
            (
                Bloque::ImagenAnclada {
                    medio,
                    x_pt: img.x,
                    y_pt: img.y,
                    ancho_pt,
                    alto_pt,
                    descripcion,
                    detras: false,
                    // (v0.43, Trabajador B) Fila que no cabe: cada
                    // foto se ancla a su párrafo portador, no a la
                    // página (ver ancla_parrafo en documento_logico.rs).
                    ancla_parrafo: true,
                    keep_next: false,
                },
                img.y,
            )
        })
        .collect()
}

/// Clasifica una imagen por su geometría y su orden de dibujo.
/// - Fondo: cubre casi toda la página (≥80% de ancho y de alto), hay
///   texto encima de ella dibujado DESPUÉS (la imagen se dibujó antes
///   que el texto que la tapa) Y el mismo objeto se repite igual en
///   2+ páginas (membrete o logo de encabezado).
/// - FondoPagina: igual que Fondo pero aparece una sola vez: es el
///   contenido de esa página (v0.42, punto 9) y va en el cuerpo,
///   anclada detrás del texto, no al encabezado.
/// - Fondo común: la misma imagen (mismo objeto, mismo rectángulo) se
///   repite en 2+ páginas (membrete o logo de encabezado).
/// - Dudosa: cubre casi toda la página pero el texto que la tapa se
///   dibujó ANTES que ella (la imagen tapa el texto): no se sabe si es
///   fondo o una foto puesta encima del texto.
/// - En línea: todo lo demás (incluida la portada: página completa sin
///   texto encima, que el escritor trata aparte).
pub(crate) fn clasificar_imagen(
    img: &ImagenExtraida,
    fragmentos: &[Fragmento],
    ancho_pagina: f32,
    alto_pagina: f32,
    repetida_igual: bool,
) -> ClaseImagen {
    let cubre_toda =
        img.ancho_pt >= 0.8 * ancho_pagina && img.alto_pt >= 0.8 * alto_pagina;
    // Texto que cae encima de la imagen: su rectángulo (x..x+ancho,
    // y-tamaño..y, la línea base es y) se solapa con el de la imagen.
    let mut texto_despues = false;
    let mut texto_antes = false;
    for frag in fragmentos {
        if frag.texto.trim().is_empty() {
            continue;
        }
        let solapa = se_solapan(
            img.x,
            img.y,
            img.x + img.ancho_pt,
            img.y + img.alto_pt,
            frag.x,
            frag.y - frag.tamano,
            frag.x + frag.ancho,
            frag.y,
        );
        if !solapa {
            continue;
        }
        if frag.orden > img.orden {
            texto_despues = true;
        } else {
            texto_antes = true;
        }
    }
    if cubre_toda && texto_despues {
        // (v0.42, punto 9) A sangre con texto encima: fondo común
        // (membrete) solo si el mismo objeto se repite igual en 2+
        // páginas; si aparece una sola vez es el contenido de esa
        // página (FondoPagina) y va en el cuerpo, no al encabezado.
        if repetida_igual {
            return ClaseImagen::Fondo;
        }
        return ClaseImagen::FondoPagina;
    }
    if cubre_toda && texto_antes && !texto_despues {
        return ClaseImagen::Dudosa;
    }
    if cubre_toda {
        // Página completa sin texto encima: portada o foto, en línea.
        return ClaseImagen::EnLinea;
    }
    // No cubre toda la página: si se repite igual en 2+ páginas es un
    // fondo común (membrete o logo de encabezado).
    if repetida_igual {
        return ClaseImagen::Fondo;
    }
    ClaseImagen::EnLinea
}

/// ¿Es este fragmento el folio de la página? (v0.31) Un folio es un
/// número solo (1-3 dígitos, o "Página N"), solo en su línea base, el
/// texto más bajo de la página y separado del cuerpo por un hueco
/// (≥15 pt). Vale para PDFs cuya caja visible es menor que el MediaBox
/// (el Cosmos: contenido en 612 pt dentro de una hoja de 792), donde
/// el folio queda fuera de la zona de pie de 55 pt y salía como
/// párrafo del cuerpo. Un número solo al final del cuerpo (p. ej. un
/// ítem de lista) no cumple: va pegado a la línea anterior.
pub(crate) fn es_folio_pagina(fragmentos: &[Fragmento], i: usize) -> bool {
    let f = &fragmentos[i];
    let t = f.texto.trim();
    let es_numero = (!t.is_empty()
        && t.chars().all(|c| c.is_ascii_digit())
        && t.chars().count() <= 3)
        || t.starts_with("Página");
    if !es_numero {
        return false;
    }
    // Solo en su línea base.
    if fragmentos
        .iter()
        .enumerate()
        .any(|(j, o)| j != i && (o.y - f.y).abs() <= 2.5)
    {
        return false;
    }
    // El texto más bajo de la página: ningún otro fragmento está más
    // abajo que él (mayor y, dentro de 2.5 pt). Y tiene que haber otro
    // texto en la página del que ser el pie: un número solo en una
    // página sin más texto no es un folio, es contenido (p. ej. el
    // valor «123» de un código de barras, único texto de su página).
    let mut hay_otro = false;
    for (j, o) in fragmentos.iter().enumerate() {
        if j == i {
            continue;
        }
        hay_otro = true;
        if o.y > f.y + 2.5 {
            return false;
        }
    }
    if !hay_otro {
        return false;
    }
    // Separado del cuerpo por un hueco (≥15 pt).
    let y_prev = fragmentos
        .iter()
        .filter(|o| o.y < f.y - 2.5)
        .map(|o| o.y)
        .fold(f32::NEG_INFINITY, f32::max);
    if y_prev == f32::NEG_INFINITY {
        return false;
    }
    f.y - y_prev >= 15.0
}

/// ¿Es esta línea una marca de producción (slug) de maquetación?
/// (v0.42, punto 2) InDesign/Quark imprimen fuera del área de texto
/// una línea con el nombre del archivo, la fecha y la hora de la
/// última salida y el número de página, p. ej. «04 Un viaje al
/// Cosmos okok 18/5/07 13:12 Página 1» (Cosmos, p. 1: era el
/// párrafo 0 del .docx). No es contenido: se filtra. La regla es
/// general y exige las TRES marcas en la MISMA línea base (los
/// fragmentos de la línea se unen en orden x): una fecha corta, una
/// hora y un marcador de página («Página N», «Page N», «Pág. N»).
/// Con las tres juntas el falso positivo es casi imposible: un
/// folio normal («Página N» solo, o un número solo) no trae fecha
/// ni hora, y una fecha o una hora en el cuerpo no trae «Página N»
/// en su misma línea. Por eso NO se exige además el nombre de
/// archivo: una línea de cuerpo con fecha + hora + «Página N» no
/// existe en la práctica, y pedir el nombre de archivo dejaría
/// fuera slugs cuyo nombre no se reconoce como tal.
pub(crate) fn es_marca_produccion(fragmentos: &[Fragmento], i: usize) -> bool {
    let f = &fragmentos[i];
    // Línea completa: todos los fragmentos en la misma base (±2.5 pt,
    // el mismo umbral que es_folio_pagina), en orden de x.
    let mut linea: Vec<&Fragmento> = fragmentos
        .iter()
        .filter(|o| (o.y - f.y).abs() <= 2.5)
        .collect();
    linea.sort_by(|a, b| {
        a.x.partial_cmp(&b.x)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let texto = linea
        .iter()
        .map(|o| o.texto.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let toks: Vec<&str> = texto.split_whitespace().collect();
    let mut hay_fecha = false;
    let mut hay_hora = false;
    let mut hay_pagina = false;
    for (k, t) in toks.iter().enumerate() {
        if es_fecha_slug(t) {
            hay_fecha = true;
        }
        if es_hora_slug(t) {
            hay_hora = true;
        }
        if es_marca_pagina_slug(t, toks.get(k + 1).copied()) {
            hay_pagina = true;
        }
    }
    hay_fecha && hay_hora && hay_pagina
}

/// Token con forma de fecha corta: d/m/aa, dd-mm-aaaa o aaaa.mm.dd
/// (separadores `/`, `-` o `.`). El año tiene 2 o 4 dígitos y va al
/// principio (ISO) o al final; día 1-31 y mes 1-12. Así «18/5/07»
/// es fecha, pero «123/456/7890» o «1/2» no lo son.
fn es_fecha_slug(t: &str) -> bool {
    let partes: Vec<&str> = t.split(|c| c == '/' || c == '-' || c == '.').collect();
    if partes.len() != 3
        || partes
            .iter()
            .any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()))
    {
        return false;
    }
    let anio_primero = partes[0].len() == 4 && partes[1].len() <= 2 && partes[2].len() <= 2;
    let anio_ultimo =
        (partes[2].len() == 2 || partes[2].len() == 4) && partes[0].len() <= 2 && partes[1].len() <= 2;
    if !anio_primero && !anio_ultimo {
        return false;
    }
    let n: Vec<u32> = partes
        .iter()
        .filter_map(|p| p.parse::<u32>().ok())
        .collect();
    if n.len() != 3 {
        return false;
    }
    let (dia, mes) = if anio_primero { (n[2], n[1]) } else { (n[0], n[1]) };
    (1..=31).contains(&dia) && (1..=12).contains(&mes)
}

/// Token con forma de hora: h:mm o hh:mm, con segundos opcionales.
/// Horas 0-23, minutos y segundos 0-59. Así «13:12» es hora, pero
/// «25:99» o «12:3» no lo son.
fn es_hora_slug(t: &str) -> bool {
    let partes: Vec<&str> = t.split(':').collect();
    if !(partes.len() == 2 || partes.len() == 3)
        || partes[0].len() > 2
        || partes
            .iter()
            .any(|p| p.is_empty() || p.len() > 2 || !p.chars().all(|c| c.is_ascii_digit()))
    {
        return false;
    }
    let n: Vec<u32> = partes
        .iter()
        .filter_map(|p| p.parse::<u32>().ok())
        .collect();
    if n.len() != partes.len() {
        return false;
    }
    n[0] <= 23
        && n[1] <= 59
        && (partes.len() == 2 || n[2] <= 59)
}

/// «Página N» / «Page N» / «Pág. N»: la palabra (`t`) y el número
/// que la sigue (`siguiente`, None si es el último token de la
/// línea). Sin tilde también vale («Pagina 1»). Un número solo no
/// es marcador: el folio «1» no marca una línea como slug.
fn es_marca_pagina_slug(t: &str, siguiente: Option<&str>) -> bool {
    let palabra: String = t
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' => 'u',
            otro => otro,
        })
        .collect();
    let es_palabra = matches!(palabra.as_str(), "pagina" | "page" | "pag." | "pag");
    es_palabra
        && siguiente.map_or(false, |s| {
            !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
        })
}

/// Mide los márgenes del documento desde el área de texto del PDF:
/// el texto horizontal y los bordes dibujados (tablas) más extremos
/// de las páginas de contenido (la portada, a sangre, no cuenta).
/// Izquierda = el x menor de texto o borde; derecha = el menor
/// (ancho - x mayor) de las páginas; arriba = la parte alta del
/// primer renglón o la primera regla de la primera página de
/// contenido; abajo = el menor entre el margen superior y el espacio
/// bajo el último renglón de la última página (una página corta no
/// dice nada del margen inferior). Devuelve (arriba, derecha, abajo,
/// izquierda) en puntos.
pub(crate) fn medir_margenes(
    paginas: &[crate::pdf_entrada::PaginaExtraida],
    es_portada: bool,
    repetidos: Option<&crate::reconstruccion_encabezado_pie::RepetidosDetectados>,
) -> (f32, f32, f32, f32) {
    let por_defecto = (72.0, 72.0, 72.0, 72.0);
    // (v0.31) Izquierda/derecha por MEDIANA de las páginas, no por el
    // mínimo global: una sola página a sangre (la portada de un libro,
    // una banda de capítulo a todo lo ancho) ponía los márgenes a 0 y
    // el cuerpo salía a todo lo ancho (el Cosmos: 53 pt reales medidos
    // en 229 de 230 páginas). La mediana es el margen típico del
    // documento; las páginas atípicas no lo mueven. En documentos
    // apaisados (diapositivas: el contenido es posicional, sin
    // márgenes) se conserva el mínimo global, que es el borde del
    // contenido. Arriba/abajo siguen por mínimo global (ya correcto).
    let mut min_x_pags: Vec<f32> = Vec::new();
    let mut min_der_pags: Vec<f32> = Vec::new();
    let mut n_vertical = 0usize;
    let mut n_paginas = 0usize;
    // Arriba: la parte alta del primer renglón de cada página de
    // contenido (el menor de todas: la primera página puede empezar
    // con un título, que lleva su propio "antes" de estilo y falsea
    // la medición). Abajo: el menor espacio bajo el último renglón
    // de las páginas (la página más llena marca el margen inferior).
    let mut arriba_min = f32::INFINITY;
    let mut abajo_min = f32::INFINITY;
    // (v0.81, R109) El mobiliario repetido no marca el margen: el
    // encabezado corrido a y~15 ponía el margen superior en 15 pt
    // (y el inferior, arrastrado, en ~14) en documentos con margen
    // real de 51-62 pt; cada página ganaba ~72-90 pt de alto útil
    // y el cuerpo arrancaba pegado al encabezado (informe/catálogo/
    // artículo: ninguna palabra del cuerpo en sitio). Se mide
    // también sin los fragmentos repetidos y se adopta esa
    // medición solo si difiere >12 pt de la clásica (guarda: sin
    // mobiliario claro, la medición de siempre queda intacta).
    let mut arriba_sin_min = f32::INFINITY;
    let mut abajo_sin_min = f32::INFINITY;
    let mut hay_contenido = false;
    for (i, pagina) in paginas.iter().enumerate() {
        if es_portada && i == 0 {
            continue;
        }
        let ancho = pagina.ancho_efectivo();
        let alto = pagina.alto_efectivo();
        n_paginas += 1;
        if alto > ancho {
            n_vertical += 1;
        }
        let mut min_x_pag = f32::INFINITY;
        let mut max_x_pag = f32::NEG_INFINITY;
        let mut arriba_pag = f32::INFINITY;
        let mut abajo_pag = f32::NEG_INFINITY;
        let mut arriba_sin_pag = f32::INFINITY;
        let mut abajo_sin_pag = f32::NEG_INFINITY;
        let mascara_repetido: Vec<bool> = match repetidos {
            Some(r) if !r.encabezado.is_empty() || !r.pie.is_empty() => {
                crate::reconstruccion_encabezado_pie::marcar_repetidos(
                    &pagina.fragmentos,
                    pagina,
                    r,
                )
            }
            _ => vec![false; pagina.fragmentos.len()],
        };
        // Las coordenadas ya están en espacio de visualización
        // (v0.18: leer_pagina gira la geometría con /Rotate): cada
        // fragmento se mide por su caja. Si el texto queda horizontal
        // (sin girar, 180°, o texto Tm que la rotación deja horizontal)
        // es el rectángulo de siempre; si queda en vertical (90°/270°)
        // su ancho corre en y y su ascenso en x (a la derecha en 90°,
        // a la izquierda en 270°). El texto girado con Tm en una
        // página sin girar no marca los márgenes; en una página girada
        // el ángulo viene de /Rotate y todo el texto cuenta.
        for (fi, frag) in pagina.fragmentos.iter().enumerate() {
            if frag.texto.trim().is_empty()
                || (pagina.rotacion == 0 && frag.angulo.abs() > 1.0)
                // (v0.31) El folio no marca los márgenes: un folio a la
                // izquierda (páginas pares) falseaba el margen
                // izquierdo y uno a la derecha el derecho.
                || es_folio_pagina(&pagina.fragmentos, fi)
            {
                continue;
            }
            hay_contenido = true;
            let (x0, x1, y0, y1) = if frag.angulo.abs() <= 1.0 {
                (
                    frag.x,
                    frag.x + frag.ancho,
                    frag.y - 0.9 * frag.tamano,
                    frag.y + 0.25 * frag.tamano,
                )
            } else if pagina.rotacion == 270 {
                (
                    frag.x - 0.9 * frag.tamano,
                    frag.x + 0.25 * frag.tamano,
                    frag.y,
                    frag.y + frag.ancho,
                )
            } else {
                (
                    frag.x - 0.25 * frag.tamano,
                    frag.x + 0.9 * frag.tamano,
                    frag.y,
                    frag.y + frag.ancho,
                )
            };
            min_x_pag = min_x_pag.min(x0);
            max_x_pag = max_x_pag.max(x1);
            // Parte alta del renglón y parte baja (en vertical, los
            // extremos del tramo).
            arriba_pag = arriba_pag.min(y0);
            abajo_pag = abajo_pag.max(y1);
            if !mascara_repetido.get(fi).copied().unwrap_or(false) {
                arriba_sin_pag = arriba_sin_pag.min(y0);
                abajo_sin_pag = abajo_sin_pag.max(y1);
            }
        }
        // Bordes dibujados (tablas): llegan al margen aunque el texto
        // esté centrado. Se ignoran las líneas pegadas al borde de la
        // página (decorativas a sangre, no márgenes).
        // (v0.31) El tope inferior del cuerpo de esta página (la base
        // más baja del texto que no es folio): una regla por debajo de
        // él es mobiliario del pie (la barra gris junto al folio), no
        // marca ni el margen derecho ni el inferior.
        let y_cuerpo_max = pagina
            .fragmentos
            .iter()
            .enumerate()
            .filter(|(fi, f)| {
                !f.texto.trim().is_empty()
                    && !(pagina.rotacion == 0 && f.angulo.abs() > 1.0)
                    && !es_folio_pagina(&pagina.fragmentos, *fi)
            })
            .map(|(_, f)| f.y + 0.25 * f.tamano)
            .fold(0.0f32, f32::max);
        for r in &pagina.reglas_verticales {
            if r.x >= 6.0 && r.x <= ancho - 6.0 {
                min_x_pag = min_x_pag.min(r.x);
                max_x_pag = max_x_pag.max(r.x);
            }
        }
        for r in &pagina.reglas_horizontales {
            // (v0.31) Una regla a sangre (banda de capítulo, filete de
            // página) no marca el margen: solo cuentan las reglas que
            // no llegan al 80% del ancho de la página. Y una regla por
            // debajo del cuerpo (mobiliario del pie) tampoco.
            // (R109) Una regla en zona de encabezado/pie con
            // mobiliario repetido tampoco marca el margen.
            let en_zona_mobiliario = repetidos.map_or(false, |rep| {
                (!rep.encabezado.is_empty() && r.y < 60.0)
                    || (!rep.pie.is_empty() && r.y > alto - 55.0)
            });
            if r.y >= 6.0
                && r.y <= alto - 6.0
                && (r.x1 - r.x0) < 0.8 * ancho
                && r.y <= y_cuerpo_max
                && !en_zona_mobiliario
            {
                min_x_pag = min_x_pag.min(r.x0);
                max_x_pag = max_x_pag.max(r.x1);
                arriba_pag = arriba_pag.min(r.y);
                abajo_pag = abajo_pag.max(r.y);
            }
        }
        if min_x_pag.is_finite() {
            min_x_pags.push(min_x_pag);
            min_der_pags.push(ancho - max_x_pag);
        }
        if arriba_pag.is_finite() {
            arriba_min = arriba_min.min(arriba_pag);
        }
        if abajo_pag.is_finite() {
            abajo_min = abajo_min.min(alto - abajo_pag);
        }
        if arriba_sin_pag.is_finite() {
            arriba_sin_min = arriba_sin_min.min(arriba_sin_pag);
        }
        if abajo_sin_pag.is_finite() {
            abajo_sin_min = abajo_sin_min.min(alto - abajo_sin_pag);
        }
    }
    if !hay_contenido || min_x_pags.is_empty() {
        return por_defecto;
    }
    let redondear = |v: f32| (v * 2.0).round() / 2.0;
    // Mediana de una lista (media de los dos centrales si es par).
    let mediana = |mut v: Vec<f32>| -> f32 {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let n = v.len();
        if n % 2 == 1 {
            v[n / 2]
        } else {
            (v[n / 2 - 1] + v[n / 2]) / 2.0
        }
    };
    // Documento vertical: la mediana (el margen típico). Documento
    // apaisado: el mínimo global (el borde del contenido).
    let vertical = n_paginas > 0 && n_vertical * 2 >= n_paginas;
    let (min_x, min_der) = if vertical {
        (mediana(min_x_pags), mediana(min_der_pags))
    } else {
        (
            min_x_pags.iter().cloned().fold(f32::INFINITY, f32::min),
            min_der_pags.iter().cloned().fold(f32::INFINITY, f32::min),
        )
    };
    let izquierda = redondear(min_x.clamp(0.0, 144.0));
    let derecha = redondear(min_der.clamp(0.0, 144.0));
    // Arriba/abajo se limitan a 72 pt (1 pulgada): la medición desde
    // la primera/última línea incluye el espacio sobre ella (el "antes"
    // de un título o el acolchado de una celda de tabla) y sobreestima
    // el margen; los márgenes de Word rara vez superan 1".
    // (R109) Sin mobiliario solo si la diferencia es clara (>12 pt):
    // un encabezado pegado al cuerpo no es mobiliario separable.
    // Guarda extra medida: solo si el margen clásico es
    // implausiblemente pequeño (<36 pt, el encabezado pegado al
    // borde). En el pesado el clásico es 41 pt y el sin-mobiliario
    // 68,5 (correcto en geometría) pero adoptar solo el margen
    // sin rehacer los espaciadores contra él regresaba 38->40 pp.
    let arriba_adoptado = arriba_sin_min.is_finite()
        && arriba_min.is_finite()
        && arriba_min < 36.0
        && arriba_sin_min - arriba_min > 12.0;
    let arriba_crudo = if arriba_adoptado {
        arriba_sin_min
    } else {
        arriba_min
    };
    let arriba = if arriba_crudo.is_finite() {
        redondear(arriba_crudo.clamp(0.0, 72.0))
    } else {
        72.0
    };
    let abajo_crudo = if arriba_adoptado
        && abajo_sin_min.is_finite()
        && abajo_min.is_finite()
        && abajo_sin_min - abajo_min > 12.0
    {
        abajo_sin_min
    } else {
        abajo_min
    };
    let abajo = if abajo_crudo.is_finite() {
        redondear(abajo_crudo.min(arriba).clamp(0.0, 72.0))
    } else {
        arriba
    };
    (arriba, derecha, abajo, izquierda)
}

/// Margen superior mínimo por sección por el membrete (v0.45, WC).
///
/// Cuando una sección lleva un fondo en el encabezado (membrete),
/// el cuerpo no puede empezar dentro de él: el margen superior de
/// la sección debe ser al menos el borde inferior pintado del fondo
/// más el hueco hasta el primer contenido del cuerpo. El hueco se
/// mide por página: la parte alta (y − 0.9×tamaño, la misma fórmula
/// que `medir_margenes`) del primer fragmento de cuerpo por debajo
/// del borde pintado, sin folios; el tope de la sección es el mínimo
/// de esos primeros contenidos sobre sus páginas (el título del
/// padrón empieza a ~171 pt con el membrete hasta 163 pt). Solo
/// fondos de encabezado: los que empiezan en o por encima del
/// margen superior actual y terminan bien por encima de la mitad de
/// la página (un fondo a página completa no es un membrete: no
/// empuja el cuerpo). Devuelve una entrada por sección (el mayor
/// entre el tope y el margen superior global), en el mismo orden que
/// `fondos_seccion` y `secciones_pagina`; vacío si no hay secciones
/// con fondos.
pub(crate) fn topes_por_membrete(
    paginas: &[crate::pdf_entrada::PaginaExtraida],
    fondos: &[crate::documento_logico::Fondo],
    fondos_seccion: &[Vec<usize>],
    secciones_pagina: &[u32],
    margen_superior: f32,
) -> Vec<f32> {
    let mut topes = vec![margen_superior; fondos_seccion.len()];
    if fondos.is_empty() || paginas.is_empty() {
        return topes;
    }
    for (s, fondos_s) in fondos_seccion.iter().enumerate() {
        let primera = secciones_pagina
            .get(s)
            .copied()
            .unwrap_or(1)
            .saturating_sub(1) as usize;
        let ultima = secciones_pagina
            .get(s + 1)
            .copied()
            .unwrap_or(paginas.len() as u32 + 1)
            .saturating_sub(1) as usize;
        let alto_pag = paginas
            .get(primera)
            .map(|p| p.alto_efectivo())
            .unwrap_or(0.0);
        let mut tope = margen_superior;
        for &idx in fondos_s {
            let Some(f) = fondos.get(idx) else {
                continue;
            };
            let (_x0, y0, _x1, y1) = f.pintado;
            // Solo fondo de encabezado: empieza en o por encima del
            // margen superior y termina bien por encima de media
            // página (un fondo a página completa no empuja el cuerpo).
            if y0 > margen_superior + 1.0 || y1 <= y0 || y1 >= 0.5 * alto_pag {
                continue;
            }
            // Primer contenido del cuerpo por debajo del fondo, en
            // las páginas de la sección (el mínimo sobre las páginas:
            // el margen vale para todas y debe despejar la más alta).
            let mut primero: Option<f32> = None;
            for pagina in paginas
                .iter()
                .take(ultima.min(paginas.len()))
                .skip(primera)
            {
                for (fi, frag) in pagina.fragmentos.iter().enumerate() {
                    if frag.texto.trim().is_empty()
                        || (pagina.rotacion == 0 && frag.angulo.abs() > 1.0)
                        || es_folio_pagina(&pagina.fragmentos, fi)
                    {
                        continue;
                    }
                    let y_top = frag.y - 0.9 * frag.tamano;
                    if y_top > y1 {
                        primero = Some(primero.map_or(y_top, |m: f32| m.min(y_top)));
                    }
                }
            }
            match primero {
                // El cuerpo empieza en p: el margen llega hasta ahí
                // (nunca por debajo del borde pintado + 2 pt).
                Some(p) => tope = tope.max(p).max(y1 + 2.0),
                // Sin contenido medido bajo el fondo: al menos su
                // borde inferior + un hueco mínimo.
                None => tope = tope.max(y1 + 2.0),
            }
        }
        topes[s] = tope;
    }
    topes
}

/// Bloque para un dibujo de vectores (v0.10, regla híbrida): si es
/// una figura simple (línea, rectángulo, triángulo o elipse) sale
/// como forma nativa de Word (Bloque::Forma, editable); si no, se
/// rasteriza a PNG como en v0.9 (Bloque::Dibujo). Devuelve None si
/// la rasterización falla. Los contadores del reporte se actualizan
/// aquí, en el único sitio donde se decide el destino de un dibujo.
/// Fusiona un rectángulo con relleno en línea con una banda de
/// imágenes adyacente (v0.22): el panel gris de una portada junto a
/// su foto sale como una sola fila en un párrafo, en vez de apilarse
/// en vertical. Solo si comparten banda (|Δy| ≤ 12 pt), son
/// adyacentes en x (hueco ≤ 24 pt: la portada del Cosmos deja 20 pt
/// entre sus dos mitades), tienen casi la misma altura (≤ 24 pt) y
/// juntas caben en el ancho útil. La banda debe seguir
/// siendo solo imágenes (si ya lleva una forma, no se fusiona: no
/// se guarda la x de sus elementos). El bloque de la banda queda
/// sustituido por la fila mezclada, en orden de x y con la
/// alineación recalculada sobre el rango combinado. Devuelve true
/// si fusionó.
pub(crate) fn fusionar_forma_en_banda(
    dib: &crate::pdf_entrada::DibujoVectorial,
    bloque: &Bloque,
    bandas: &[(f32, Vec<&ImagenExtraida>)],
    bloques_grupo: &mut Vec<(Bloque, f32)>,
    ancho_efectivo: f32,
) -> bool {
    let (forma, grosor_pt, color_trazo, color_relleno, con_trazo, polilineas) = match bloque {
        Bloque::Forma {
            forma,
            grosor_pt,
            color_trazo,
            color_relleno,
            con_trazo,
            polilineas,
            texto_dentro,
            ..
        } => {
            // (v0.60, R12) Una forma con texto dentro no se fusiona
            // en la banda: ElementoFila no lleva texto y se perdería.
            if !texto_dentro.is_empty() {
                return false;
            }
            (
                *forma,
                *grosor_pt,
                *color_trazo,
                *color_relleno,
                *con_trazo,
                polilineas,
            )
        }
        _ => return false,
    };
    for (y0, lista) in bandas {
        if (dib.y - *y0).abs() > 12.0 {
            continue;
        }
        let alto_banda = lista.iter().map(|i| i.alto_pt).fold(0.0f32, f32::max);
        if (dib.alto_pt - alto_banda).abs() > 24.0 {
            continue;
        }
        let x0_banda = lista.iter().map(|i| i.x).fold(f32::INFINITY, f32::min);
        let x1_banda = lista
            .iter()
            .map(|i| i.x + i.ancho_pt)
            .fold(0.0f32, f32::max);
        let x0_forma = dib.x;
        let x1_forma = dib.x + dib.ancho_pt;
        let adyacente = (x1_forma <= x0_banda + 24.0 && x1_forma >= x0_banda - 24.0)
            || (x0_forma <= x1_banda + 24.0 && x0_forma >= x1_banda - 24.0);
        if !adyacente {
            continue;
        }
        let x0 = x0_banda.min(x0_forma);
        let x1 = x1_banda.max(x1_forma);
        if x1 - x0 > ancho_efectivo {
            continue;
        }
        // El bloque de la banda, en bloques_grupo, por su y.
        let Some(pos) = bloques_grupo.iter().position(|(b, y)| {
            (*y - *y0).abs() < 0.01
                && matches!(b, Bloque::Imagen { .. } | Bloque::FilaImagenes { .. })
        }) else {
            continue;
        };
        // Elementos actuales de la banda (solo imágenes).
        let (elementos, espacio_antes_pt) = match &bloques_grupo[pos].0 {
            Bloque::Imagen {
                medio,
                ancho_pt,
                alto_pt,
                descripcion,
                espacio_antes_pt,
                ..
            } => (
                vec![ElementoFila::Imagen {
                    medio: *medio,
                    ancho_pt: *ancho_pt,
                    alto_pt: *alto_pt,
                    descripcion: descripcion.clone(),
                    hueco_antes_pt: 0.0,
                }],
                *espacio_antes_pt,
            ),
            Bloque::FilaImagenes {
                imagenes,
                espacio_antes_pt,
                ..
            } => {
                if imagenes
                    .iter()
                    .any(|el| matches!(el, ElementoFila::Forma { .. }))
                {
                    continue;
                }
                (imagenes.clone(), *espacio_antes_pt)
            }
            _ => continue,
        };
        // Las imágenes de la banda, con su x del PDF: se construyeron
        // en el mismo orden que la lista, así que se emparejan.
        if elementos.len() != lista.len() {
            continue;
        }
        let mut con_x: Vec<(f32, ElementoFila)> = Vec::new();
        for (img, el) in lista.iter().zip(elementos.into_iter()) {
            con_x.push((img.x, el));
        }
        con_x.push((
            dib.x,
            ElementoFila::Forma {
                forma,
                ancho_pt: dib.ancho_pt,
                alto_pt: dib.alto_pt,
                grosor_pt,
                color_trazo,
                color_relleno,
                con_trazo,
                polilineas: polilineas.clone(),
                hueco_antes_pt: 0.0,
                punteado: dib.punteado,
            },
        ));
        con_x.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        // Huecos medidos del PDF (v0.27): distancia entre el borde
        // derecho del anterior y el izquierdo de este.
        let mut x1_prev = f32::NEG_INFINITY;
        for (x, el) in con_x.iter_mut() {
            let hueco = if x1_prev.is_finite() {
                (*x - x1_prev).max(0.0)
            } else {
                0.0
            };
            el.fijar_hueco(hueco);
            x1_prev = *x + el.ancho_pt();
        }
        let elementos: Vec<ElementoFila> = con_x.into_iter().map(|(_, el)| el).collect();
        let alineacion = alineacion_imagen(x0, x1, ancho_efectivo);
        bloques_grupo[pos].0 = Bloque::FilaImagenes {
            imagenes: elementos,
            alineacion,
            espacio_antes_pt,
        };
        return true;
    }
    false
}

#[cfg(test)]
mod pruebas_marca_produccion {
    use super::*;

    fn fragmento(x: f32, y: f32, texto: &str) -> Fragmento {
        Fragmento {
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

    /// El slug del Cosmos (p. 1) repartido en fragmentos de una misma
    /// línea base, como lo extrae el motor.
    fn slug_cosmos() -> Vec<Fragmento> {
        let palabras = [
            "04",
            "Un",
            "viaje",
            "al",
            "Cosmos",
            "okok",
            "18/5/07",
            "13:12",
            "Página",
            "1",
        ];
        palabras
            .iter()
            .enumerate()
            .map(|(k, p)| fragmento(6.0 + k as f32 * 12.0, 100.0, p))
            .collect()
    }

    #[test]
    fn slug_cosmos_es_marca() {
        let frags = slug_cosmos();
        for i in 0..frags.len() {
            assert!(
                es_marca_produccion(&frags, i),
                "el fragmento {} ({}) debe ser marca",
                i,
                frags[i].texto
            );
        }
    }

    #[test]
    fn variante_iso_y_page_en_ingles_es_marca() {
        let frags = vec![
            fragmento(10.0, 50.0, "informe-final.pdf"),
            fragmento(90.0, 50.0, "2007-05-18"),
            fragmento(150.0, 50.0, "09:05:30"),
            fragmento(200.0, 50.0, "Page"),
            fragmento(230.0, 50.0, "3"),
        ];
        assert!(es_marca_produccion(&frags, 0));
    }

    #[test]
    fn folio_solo_no_es_marca() {
        let frags = vec![
            fragmento(300.0, 700.0, "Página"),
            fragmento(340.0, 700.0, "1"),
        ];
        assert!(!es_marca_produccion(&frags, 0));
        assert!(!es_marca_produccion(&frags, 1));
    }

    #[test]
    fn fecha_y_hora_sin_pagina_no_es_marca() {
        // Contenido real: una fecha y una hora en el cuerpo, sin
        // marcador de página en la línea.
        let frags = vec![
            fragmento(50.0, 100.0, "El"),
            fragmento(70.0, 100.0, "18/5/07"),
            fragmento(120.0, 100.0, "a"),
            fragmento(140.0, 100.0, "las"),
            fragmento(170.0, 100.0, "13:12"),
            fragmento(210.0, 100.0, "salió"),
            fragmento(250.0, 100.0, "el"),
            fragmento(270.0, 100.0, "tren."),
        ];
        for i in 0..frags.len() {
            assert!(!es_marca_produccion(&frags, i), "fragmento {}", i);
        }
    }

    #[test]
    fn fecha_y_pagina_sin_hora_no_es_marca() {
        let frags = vec![
            fragmento(50.0, 100.0, "18/5/07"),
            fragmento(120.0, 100.0, "Página"),
            fragmento(170.0, 100.0, "1"),
        ];
        assert!(!es_marca_produccion(&frags, 0));
    }

    #[test]
    fn hora_y_pagina_sin_fecha_no_es_marca() {
        let frags = vec![
            fragmento(50.0, 100.0, "13:12"),
            fragmento(120.0, 100.0, "Página"),
            fragmento(170.0, 100.0, "1"),
        ];
        assert!(!es_marca_produccion(&frags, 0));
    }

    #[test]
    fn fecha_invalida_no_es_marca() {
        // Mes 13 y día 32 no son fecha: no se filtra nada.
        let frags = vec![
            fragmento(50.0, 100.0, "32/13/07"),
            fragmento(120.0, 100.0, "13:12"),
            fragmento(170.0, 100.0, "Página"),
            fragmento(220.0, 100.0, "1"),
        ];
        assert!(!es_marca_produccion(&frags, 0));
    }

    #[test]
    fn marcas_en_distinta_linea_no_es_marca() {
        // Fecha, hora y «Página N» en TRES líneas distintas no forman
        // un slug: cada línea se juzga sola.
        let frags = vec![
            fragmento(50.0, 100.0, "18/5/07"),
            fragmento(50.0, 120.0, "13:12"),
            fragmento(50.0, 140.0, "Página"),
            fragmento(90.0, 140.0, "1"),
        ];
        for i in 0..frags.len() {
            assert!(!es_marca_produccion(&frags, i), "fragmento {}", i);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::pdf_entrada::FormatoImagen;

    fn imagen(x: f32, y: f32, ancho: f32, alto: f32, orden: u32) -> ImagenExtraida {
        ImagenExtraida {
            x,
            y,
            ancho_pt: ancho,
            alto_pt: alto,
            datos: vec![],
            formato: FormatoImagen::Jpeg,
            nombre: "Im0".to_string(),
            id_objeto: (1, 0),
            orden,
            mcid: None,
            descripcion: None,
            ejes_alineados: true,
            espejo_x: false,
            espejo_y: false,
            rect_original: None,
        }
    }

    fn fragmento(texto: &str, x: f32, y: f32, tamano: f32, ancho: f32, orden: u32) -> Fragmento {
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
            orden,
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
    fn a_sangre_con_texto_encima_unica_es_fondo_pagina() {
        // La portada del Cosmos: grabado a sangre (280×281 sobre
        // panel de 294×288) con el título encima, que no se repite
        // en ninguna otra página: contenido de esa página, no
        // membrete (v0.42, punto 9).
        let img = imagen(10.0, 5.0, 280.0, 281.0, 0);
        let frags = vec![fragmento("Un viaje al Cosmos", 100.0, 100.0, 20.0, 150.0, 1)];
        assert_eq!(
            clasificar_imagen(&img, &frags, 294.0, 288.0, false),
            ClaseImagen::FondoPagina
        );
    }

    fn celda_sombreada(hex: &str) -> crate::documento_logico::Celda {
        let mut c = crate::documento_logico::Celda::vacia();
        c.sombreado = Some(hex.to_string());
        c
    }

    fn tabla_encabezado_sombreado() -> Bloque {
        // Tabla 504 pt (5 cols) con encabezado sombreado 1F4E79 y
        // una fila de datos: la fila del encabezado va de y=90 a
        // y=109 (baselines 100 y 119, fuente 10).
        Bloque::Tabla {
            anchos_pt: vec![110.0, 90.0, 90.0, 90.0, 124.0],
            encabezado: Some(vec![celda_sombreada("1F4E79"); 5]),
            filas: vec![vec![crate::documento_logico::Celda::vacia(); 5]],
            con_bordes: true,
            bordes_medidos: None,
            titulo: None,
            medidas_fila: vec![(100.0, 1, 10.0), (119.0, 1, 10.0)],
            relleno_vertical_pt: 8.0,
            x_pt: Some(54.0),
            sangria_pt: 0.0,
        }
    }

    fn forma_banda(x: f32, y: f32, ancho: f32, alto: f32, color: (u8, u8, u8)) -> Bloque {
        Bloque::Forma {
            forma: crate::pdf_entrada::FormaNativa::Rectangulo,
            x_pt: x,
            y_pt: y,
            ancho_pt: ancho,
            alto_pt: alto,
            grosor_pt: 0.0,
            color_trazo: (0, 0, 0),
            color_relleno: Some(color),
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

    #[test]
    fn fondo_duplicado_de_tabla_se_quita() {
        // (v0.61, R14) La banda azul del encabezado (504×19 en la
        // misma caja y color que la fila sombreada) no se emite
        // también como forma.
        let mut bloques = vec![
            (tabla_encabezado_sombreado(), 90.0),
            (
                forma_banda(54.0, 90.0, 504.0, 19.0, (0x1F, 0x4E, 0x79)),
                90.0,
            ),
        ];
        assert_eq!(quitar_fondos_duplicados_de_tabla(&mut bloques), 1);
        assert_eq!(bloques.len(), 1);
        assert!(matches!(bloques[0].0, Bloque::Tabla { .. }));
    }

    #[test]
    fn fondo_de_tabla_sin_sombreado_se_conserva() {
        // Sin sombreado en la fila, la forma es el único fondo.
        let mut tabla = tabla_encabezado_sombreado();
        if let Bloque::Tabla { encabezado, .. } = &mut tabla {
            *encabezado = Some(vec![crate::documento_logico::Celda::vacia(); 5]);
        }
        let mut bloques = vec![
            (tabla, 90.0),
            (
                forma_banda(54.0, 90.0, 504.0, 19.0, (0x1F, 0x4E, 0x79)),
                90.0,
            ),
        ];
        assert_eq!(quitar_fondos_duplicados_de_tabla(&mut bloques), 0);
        assert_eq!(bloques.len(), 2);
    }

    #[test]
    fn panel_mismo_color_en_otra_altura_se_conserva() {
        // Un panel del mismo color pero en otra altura (44 pt, como
        // «Meta del trimestre») no es el fondo de la fila.
        let mut bloques = vec![
            (tabla_encabezado_sombreado(), 90.0),
            (
                forma_banda(54.0, 200.0, 504.0, 44.0, (0x1F, 0x4E, 0x79)),
                200.0,
            ),
        ];
        assert_eq!(quitar_fondos_duplicados_de_tabla(&mut bloques), 0);
        assert_eq!(bloques.len(), 2);
    }

    #[test]
    fn a_sangre_con_texto_encima_repetida_es_fondo() {
        // El mismo caso, pero el objeto se repite igual en 2+
        // páginas: fondo común (membrete) y va al encabezado.
        let img = imagen(10.0, 5.0, 280.0, 281.0, 0);
        let frags = vec![fragmento("Título", 100.0, 100.0, 20.0, 150.0, 1)];
        assert_eq!(
            clasificar_imagen(&img, &frags, 294.0, 288.0, true),
            ClaseImagen::Fondo
        );
    }

    #[test]
    fn a_sangre_sin_texto_encima_es_en_linea() {
        // Página completa sin texto encima: portada o foto, en línea.
        let img = imagen(0.0, 0.0, 290.0, 285.0, 0);
        assert_eq!(
            clasificar_imagen(&img, &[], 294.0, 288.0, false),
            ClaseImagen::EnLinea
        );
    }

    #[test]
    fn pequena_repetida_sigue_siendo_fondo() {
        // Logo pequeño repetido igual: fondo común, como antes.
        let img = imagen(20.0, 20.0, 60.0, 20.0, 0);
        assert_eq!(
            clasificar_imagen(&img, &[], 612.0, 792.0, true),
            ClaseImagen::Fondo
        );
    }

    #[test]
    fn pequena_unica_sigue_en_linea() {
        // Foto pequeña que no se repite: en línea, como antes.
        let img = imagen(20.0, 20.0, 200.0, 150.0, 0);
        assert_eq!(
            clasificar_imagen(&img, &[], 612.0, 792.0, false),
            ClaseImagen::EnLinea
        );
    }
}

#[cfg(test)]
mod pruebas_topes_membrete {
    use super::*;
    use crate::documento_logico::Fondo;
    use crate::pdf_entrada::PaginaExtraida;

    fn frag(x: f32, y: f32, tamano: f32, ancho: f32, texto: &str) -> Fragmento {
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
            ancho_pt: 792.0,
            alto_pt: 1224.0,
            cropbox: None,
            cropbox_descartado: None,
            cropbox_descartado_por_figura: false,
            rotacion: 0,
            fragmentos,
            tiene_imagen: true,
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

    fn fondo(pintado: (f32, f32, f32, f32)) -> Fondo {
        Fondo {
            medio: 0,
            x_pt: pintado.0,
            y_pt: pintado.1,
            ancho_pt: pintado.2 - pintado.0,
            alto_pt: pintado.3 - pintado.1,
            pintado,
        }
    }

    #[test]
    fn membrete_empuja_el_margen_hasta_el_primer_contenido() {
        // Padrón: membrete pintado y 29.1–163.0 pt; el título
        // empieza a 190.4 pt de baseline (y − 0.9×12 = 179.6 pt de
        // parte alta). El tope es el primer contenido bajo el fondo,
        // no el margen global de 72 pt.
        let paginas = vec![
            pagina(1, vec![frag(363.6, 190.4, 12.0, 132.8, "PADRÓN OFICIAL")]),
            pagina(2, vec![frag(363.6, 190.4, 12.0, 132.8, "PADRÓN OFICIAL")]),
        ];
        let fondos = vec![fondo((21.0, 29.1, 770.0, 163.0))];
        let topes = topes_por_membrete(&paginas, &fondos, &[vec![], vec![0]], &[1, 2], 72.0);
        assert_eq!(topes.len(), 2);
        assert_eq!(topes[0], 72.0, "la sección sin fondo no se mueve");
        assert!(
            (topes[1] - 179.6).abs() < 0.5,
            "tope de la sección con membrete: {}",
            topes[1]
        );
    }

    #[test]
    fn fondo_a_pagina_completa_no_empuja_el_cuerpo() {
        // Un fondo que cubre casi toda la página no es un membrete:
        // el margen superior queda en el global.
        let paginas = vec![pagina(
            1,
            vec![frag(36.5, 200.0, 11.0, 300.0, "Cuerpo")],
        )];
        let fondos = vec![fondo((0.0, 0.0, 792.0, 1224.0))];
        let topes = topes_por_membrete(&paginas, &fondos, &[vec![0]], &[1], 72.0);
        assert_eq!(topes, vec![72.0]);
    }

    #[test]
    fn sin_fondos_no_hay_topes() {
        let paginas = vec![pagina(
            1,
            vec![frag(36.5, 200.0, 11.0, 300.0, "Cuerpo")],
        )];
        let topes = topes_por_membrete(&paginas, &[], &[vec![]], &[1], 72.0);
        assert_eq!(topes, vec![72.0]);
    }
}

#[cfg(test)]
mod pruebas_fondos_pie_w4 {
    use super::*;
    use crate::lineas::{Corrida, VertAlign};
    use crate::pdf_entrada::FormaNativa;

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

    fn pie(texto: &str, y: f32, fin_y: f32, tam: f32, paso: f32) -> (Bloque, f32) {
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
                sombreado: Some("1948A0".to_string()),
                capitular: None,
                sangria_izquierda_pt: None,
                keep_next: false,
                titulo_por_rol: false,
                linea_exacta_panel: false,
                fin: (fin_y, tam),
                paso_linea_pt: paso,
                borde_inferior: None,
            },
            y,
        )
    }

    fn fondo(x: f32, y: f32, ancho: f32, alto: f32) -> (Bloque, f32) {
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
            y,
        )
    }

    #[test]
    fn c1_pie_unido_toma_el_fin_de_su_ultima_parte() {
        // (v0.49, W4) REGLA C1: el pie de la Fig 38.2 se parte en
        // dos; al unirse, su `fin` debe ser el de la última parte
        // (522,0), no el de la primera (510,0): con el fin corto
        // el anclaje medía el pie corto y el panel terminaba
        // dentro de él y cortaba sus últimas líneas.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            pie("Figura 38.2. Cúmulos de", 500.0, 510.0, 7.2, 10.3),
            pie("galaxias en el campo.", 512.0, 522.0, 7.2, 10.3),
        ];
        assert_eq!(unir_pie_partido(&mut bloques), 1);
        assert_eq!(bloques.len(), 1);
        if let Bloque::Parrafo {
            corridas, fin, ..
        } = &bloques[0].0
        {
            let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
            assert_eq!(texto, "Figura 38.2. Cúmulos de galaxias en el campo.");
            assert!(
                (fin.0 - 522.0).abs() < 0.01,
                "el fin es el de la última parte: {:?}",
                fin
            );
            assert!((fin.1 - 7.2).abs() < 0.01);
        } else {
            panic!("se esperaba el pie unido, hay {:?}", bloques[0].0);
        }
    }

    #[test]
    fn c2_borde_dentro_del_pie_se_acepta_y_llega_a_su_fin() {
        // (v0.49, W4) REGLA C2, Fig 38.2 / Fig 52.4: el pie unido
        // termina en 217,16 y el borde recortado del panel cae en
        // 200, DENTRO del pie (190–217,16): sin C2 el panel se
        // rechazaría (no termina en el pie: |200 − 217,16| = 17,16
        // > 12; no es panel vacío) y cortaría su propio pie por la
        // mitad. Se acepta y el borde se extiende al final del pie.
        let bloques: Vec<(Bloque, f32)> = vec![
            fondo(0.0, 100.0, 205.9, 100.0),
            pie("Figura 38.2. Cúmulos de galaxias.", 190.0, 215.0, 7.2, 10.3),
        ];
        let pares =
            detectar_fondos_a_su_pie(&bloques, (33.5, 51.0, 33.5, 53.0), 612.0, None);
        assert_eq!(pares.len(), 1, "el panel que corta su pie se acepta (C2)");
        assert!(
            (pares[0].abajo_medida - 217.16).abs() < 0.01,
            "el borde llega al final del pie: {}",
            pares[0].abajo_medida
        );
        assert!((pares[0].paso_linea_pie - 10.3).abs() < 0.01);
    }

    #[test]
    fn c2_borde_antes_del_pie_no_se_acepta() {
        // Mismo pie, pero el borde recortado (180) termina 10 pt
        // ANTES del pie: no corta el pie, no termina en él
        // (|180 − 217,16| = 37,16 > 12) y no es panel vacío — el
        // fondo no se re-ancla. Sin esta guarda, C2 aceptaría
        // cualquier fondo cercano a su pie.
        let bloques: Vec<(Bloque, f32)> = vec![
            fondo(0.0, 100.0, 205.9, 80.0),
            pie("Figura 38.2. Cúmulos de galaxias.", 190.0, 215.0, 7.2, 10.3),
        ];
        let pares =
            detectar_fondos_a_su_pie(&bloques, (33.5, 51.0, 33.5, 53.0), 612.0, None);
        assert_eq!(pares.len(), 0, "sin C2 no hay aceptación");
    }

    fn par_fondo(paso: f32) -> FondoPie {
        FondoPie {
            x_pt: 53.0,
            ancho_pt: 205.9,
            alto_pt: 37.2,
            lista_y: 300.0,
            fondo_arriba: 300.0,
            pie_y: 300.0,
            espacio_antes_pie: 0.0,
            tam_fuente_pie: 7.2,
            paso_linea_pie: paso,
            abajo_medida: 337.2,
        }
    }

    fn dy_reanclado(paso: f32) -> (usize, f32, f32) {
        let mut bloques: Vec<(Bloque, f32)> = vec![
            fondo(0.0, 300.0, 205.9, 37.2),
            pie("Figura 47.3. Mapa.", 300.0, 330.0, 7.2, paso),
        ];
        let pares = vec![par_fondo(paso)];
        let n = reanclar_fondos_a_su_pie(&mut bloques, &pares, 53.0);
        if let Bloque::Forma {
            y_pt, alto_pt, ..
        } = &bloques[0].0
        {
            (n, *y_pt, *alto_pt)
        } else {
            panic!("se esperaba el fondo primero, hay {:?}", bloques[0].0);
        }
    }

    #[test]
    fn d_paso_exacto_mide_el_ascenso_desde_la_base_real() {
        // (v0.49, W4) REGLA D, Fig 47.3 real: paso 10,3 ≥ 1,2 ×
        // 7,2, así que el escritor emite interlineado exacto y la
        // base cae a (paso − descenso) = 10,3 − 0,25 × 7,2 = 8,5
        // del borde superior de la caja: dy = 0 + 1 + 8,5 = 9,5.
        // Con el 0,8 × 7,2 = 5,76 de antes daba 6,76 y la barra
        // quedaba ~2,7 pt demasiado alta (508,3 en vez de 511,1).
        let (n, dy, alto) = dy_reanclado(10.3);
        assert_eq!(n, 1);
        assert!((dy - 9.5).abs() < 0.01, "dy={}", dy);
        assert!((alto - 37.2).abs() < 0.01, "alto={}", alto);
    }

    #[test]
    fn d_sin_paso_medido_sigue_el_ascenso_clasico() {
        // (v0.49, W4) REGLA D, rama auto: una sola línea (paso
        // 0,0) lleva lineRule="auto" y el ascenso sigue siendo
        // ~0,8 × la fuente: dy = 0 + 1 + 5,76 = 6,76.
        let (n, dy, _) = dy_reanclado(0.0);
        assert_eq!(n, 1);
        assert!((dy - 6.76).abs() < 0.01, "dy={}", dy);
    }

    #[test]
    fn d_umbral_exactamente_en_1_2_veces_la_fuente() {
        // (v0.49, W4) REGLA D, umbral: paso 8,64 = 1,2 × 7,2 es
        // exacto (misma condición que el escritor) y el ascenso
        // es 8,64 − 1,8 = 6,84 → dy 7,84; con paso 8,0 (< 1,2×)
        // la rama auto da 5,76 → dy 6,76.
        let (n, dy, _) = dy_reanclado(8.64);
        assert_eq!(n, 1);
        assert!((dy - 7.84).abs() < 0.01, "dy={}", dy);
        let (_, dy2, _) = dy_reanclado(8.0);
        assert!((dy2 - 6.76).abs() < 0.01, "dy={}", dy2);
    }
}

#[cfg(test)]
mod pruebas_texto_en_formas {
    use super::*;
    use crate::lineas::{Corrida, VertAlign};
    use crate::pdf_entrada::FormaNativa;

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

    fn parrafo(texto: &str, y: f32, tam: f32) -> (Bloque, f32) {
        parrafo_estilo(texto, y, tam, Estilo::Normal)
    }

    fn parrafo_estilo(texto: &str, y: f32, tam: f32, estilo: Estilo) -> (Bloque, f32) {
        (
            Bloque::Parrafo {
                corridas: vec![corrida(texto, tam)],
                estilo,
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
                linea_exacta_panel: false,
                fin: (y, tam),
                paso_linea_pt: 0.0,
                borde_inferior: None,
            },
            y,
        )
    }

    fn forma(
        forma: FormaNativa,
        x: f32,
        y: f32,
        ancho: f32,
        alto: f32,
        anclado: bool,
        detras: bool,
        polilineas: Vec<Vec<(f32, f32)>>,
    ) -> (Bloque, f32) {
        (
            Bloque::Forma {
                forma,
                x_pt: x,
                y_pt: y,
                ancho_pt: ancho,
                alto_pt: alto,
                grosor_pt: 1.0,
                color_trazo: (0, 0, 0),
                color_relleno: Some((255, 242, 204)),
                con_trazo: true,
                anclado,
                detras,
                ancla_parrafo: false,
                rect_original: None,
                polilineas,
                espacio_antes_pt: 0.0,
                texto_dentro: Vec::new(),
                de_racimo: false,
            punteado: None,
            },
            y,
        )
    }

    fn textos_en(b: &Bloque) -> Vec<String> {
        match b {
            Bloque::Forma { texto_dentro, .. } => texto_dentro
                .iter()
                .map(|p| p.corridas.iter().map(|c| c.texto.as_str()).collect())
                .collect(),
            _ => panic!("se esperaba una Forma"),
        }
    }

    #[test]
    fn elipse_doc2_mueve_sus_dos_textos() {
        // (v0.60, R12) Elipse 312×99 en (150, 320) con sus dos líneas
        // centradas dentro: ambas se mueven a texto_dentro.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            forma(FormaNativa::Elipse, 150.0, 320.0, 312.0, 99.0, false, false, vec![]),
            parrafo("¡Meta del mes superada!", 360.0, 13.0),
            parrafo("112% del objetivo", 385.0, 11.0),
            parrafo("Ventas por región", 470.0, 13.0),
        ];
        let fragmentos = vec![
            frag("¡Meta del mes superada!", 210.0, 360.0, 13.0, 180.0),
            frag("112% del objetivo", 250.0, 385.0, 11.0, 110.0),
            frag("Ventas por región", 36.0, 470.0, 13.0, 120.0),
        ];
        assert_eq!(recoger_texto_en_formas(&mut bloques, &fragmentos, 612.0), 2);
        assert_eq!(bloques.len(), 2, "quedan la elipse y el título siguiente");
        assert_eq!(
            textos_en(&bloques[0].0),
            vec![
                "¡Meta del mes superada!".to_string(),
                "112% del objetivo".to_string()
            ]
        );
    }

    #[test]
    fn titulo_de_seccion_que_solapa_la_elipse_no_se_mueve() {
        // (v0.60, R12) Geometría real del doc 2: elipse de 623,6×
        // 198,4 pt con centro (76,9; 306,5), sus dos rótulos
        // centrados en x≈232 y el título «Ventas por región» a
        // x=62,7 con centro 120,2: sus centros caen dentro de la
        // curva (0,26 ≤ 1) pero no comparte alineación con los
        // rótulos, así que se queda en el flujo.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            forma(
                FormaNativa::Elipse,
                -234.9,
                207.3,
                623.6,
                198.4,
                false,
                false,
                vec![],
            ),
            parrafo_estilo("¡Meta del mes superada!", 241.4, 13.0, Estilo::Titulo2),
            parrafo("112% del objetivo", 275.4, 11.0),
            parrafo_estilo("Ventas por región", 362.1, 13.0, Estilo::Titulo2),
        ];
        let fragmentos = vec![
            frag("¡Meta del mes superada!", 156.9, 241.4, 13.0, 150.0),
            frag("112% del objetivo", 189.4, 275.4, 11.0, 85.0),
            frag("Ventas por región", 62.7, 362.1, 13.0, 115.0),
        ];
        assert_eq!(recoger_texto_en_formas(&mut bloques, &fragmentos, 612.0), 2);
        assert_eq!(bloques.len(), 2, "quedan la elipse y el título");
        assert_eq!(
            textos_en(&bloques[0].0),
            vec![
                "¡Meta del mes superada!".to_string(),
                "112% del objetivo".to_string()
            ]
        );
        if let Bloque::Parrafo { corridas, .. } = &bloques[1].0 {
            let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
            assert_eq!(texto, "Ventas por región");
        } else {
            panic!("el segundo bloque debe ser el título en el flujo");
        }
    }

    #[test]
    fn rectangulo_mueve_texto_dentro() {
        let mut bloques: Vec<(Bloque, f32)> = vec![
            forma(FormaNativa::Rectangulo, 100.0, 100.0, 200.0, 60.0, false, false, vec![]),
            parrafo("Nota dentro", 130.0, 10.0),
            parrafo("Fuera del rectángulo", 200.0, 10.0),
        ];
        let fragmentos = vec![
            frag("Nota dentro", 120.0, 130.0, 10.0, 80.0),
            frag("Fuera del rectángulo", 100.0, 200.0, 10.0, 120.0),
        ];
        assert_eq!(recoger_texto_en_formas(&mut bloques, &fragmentos, 612.0), 1);
        assert_eq!(bloques.len(), 2);
        assert_eq!(textos_en(&bloques[0].0), vec!["Nota dentro".to_string()]);
    }

    #[test]
    fn panel_anclado_bajo_recoge_su_texto() {
        // (v0.61, R14) El panel NUEVO de oficio-2: rectángulo
        // anclado con relleno, 504×30 pt, con su párrafo dentro.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            forma(
                FormaNativa::Rectangulo,
                54.0,
                500.0,
                504.0,
                30.0,
                true,
                false,
                vec![],
            ),
            parrafo("NUEVO: abono orgánico en sacos", 515.0, 10.0),
            parrafo("Texto del cuerpo fuera del panel", 600.0, 10.0),
        ];
        let fragmentos = vec![
            frag("NUEVO: abono orgánico en sacos", 60.0, 515.0, 10.0, 200.0),
            frag("Texto del cuerpo fuera del panel", 60.0, 600.0, 10.0, 200.0),
        ];
        assert_eq!(recoger_texto_en_formas(&mut bloques, &fragmentos, 612.0), 1);
        assert_eq!(bloques.len(), 2);
        assert_eq!(
            textos_en(&bloques[0].0),
            vec!["NUEVO: abono orgánico en sacos".to_string()]
        );
    }

    #[test]
    fn banda_anclada_alta_no_recoge_texto() {
        // Una banda anclada alta (120 pt) no es un panel: su texto
        // sigue en el flujo.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            forma(
                FormaNativa::Rectangulo,
                0.0,
                100.0,
                612.0,
                120.0,
                true,
                false,
                vec![],
            ),
            parrafo("Título sobre la banda", 130.0, 14.0),
        ];
        let fragmentos = vec![frag("Título sobre la banda", 60.0, 130.0, 14.0, 150.0)];
        assert_eq!(recoger_texto_en_formas(&mut bloques, &fragmentos, 612.0), 0);
        assert_eq!(bloques.len(), 2);
    }

    #[test]
    fn triangulo_centro_dentro_borde_fuera() {
        // Triángulo con vértice arriba al centro y base abajo:
        // (200,100), (300,200), (100,200). Centro (200,170) dentro,
        // (120,120) fuera (a esa altura el borde izquierdo está en
        // x=180).
        let puntos = vec![vec![(100.0, 0.0), (200.0, 100.0), (0.0, 100.0)]];
        let mut bloques: Vec<(Bloque, f32)> = vec![
            forma(
                FormaNativa::Triangulo,
                100.0,
                100.0,
                200.0,
                100.0,
                false,
                false,
                puntos.clone(),
            ),
            parrafo("Centro", 175.0, 10.0),
            parrafo("Esquina", 120.0, 10.0),
        ];
        let fragmentos = vec![
            frag("Centro", 180.0, 175.0, 10.0, 40.0),
            frag("Esquina", 110.0, 120.0, 10.0, 40.0),
        ];
        assert_eq!(recoger_texto_en_formas(&mut bloques, &fragmentos, 612.0), 1);
        assert_eq!(textos_en(&bloques[0].0), vec!["Centro".to_string()]);
        assert_eq!(bloques.len(), 2, "«Esquina» queda en el flujo");
    }

    #[test]
    fn solo_parte_dentro_no_se_mueve() {
        // La segunda línea de la elipse está fuera de ella: solo la
        // primera se mueve, la segunda queda en el flujo.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            forma(FormaNativa::Elipse, 150.0, 320.0, 312.0, 99.0, false, false, vec![]),
            parrafo("¡Meta del mes superada!", 360.0, 13.0),
            parrafo("112% del objetivo", 385.0, 11.0),
        ];
        let fragmentos = vec![
            frag("¡Meta del mes superada!", 210.0, 360.0, 13.0, 180.0),
            frag("112% del objetivo", 500.0, 385.0, 11.0, 110.0),
        ];
        assert_eq!(recoger_texto_en_formas(&mut bloques, &fragmentos, 612.0), 1);
        assert_eq!(bloques.len(), 2);
        assert_eq!(
            textos_en(&bloques[0].0),
            vec!["¡Meta del mes superada!".to_string()]
        );
    }

    #[test]
    fn pie_de_figura_dentro_no_se_mueve() {
        let mut bloques: Vec<(Bloque, f32)> = vec![
            forma(FormaNativa::Rectangulo, 100.0, 100.0, 200.0, 60.0, false, false, vec![]),
            parrafo("Figura 1. Texto dentro", 130.0, 10.0),
        ];
        let fragmentos = vec![frag("Figura 1. Texto dentro", 120.0, 130.0, 10.0, 140.0)];
        assert_eq!(recoger_texto_en_formas(&mut bloques, &fragmentos, 612.0), 0);
        assert_eq!(bloques.len(), 2);
    }

    #[test]
    fn titulo_por_rol_dentro_no_se_mueve() {
        let mut bloques: Vec<(Bloque, f32)> = vec![
            forma(FormaNativa::Rectangulo, 100.0, 100.0, 200.0, 60.0, false, false, vec![]),
            parrafo("Título dentro", 130.0, 10.0),
        ];
        if let Bloque::Parrafo {
            titulo_por_rol, ..
        } = &mut bloques[1].0
        {
            *titulo_por_rol = true;
        }
        let fragmentos = vec![frag("Título dentro", 120.0, 130.0, 10.0, 100.0)];
        assert_eq!(recoger_texto_en_formas(&mut bloques, &fragmentos, 612.0), 0);
        assert_eq!(bloques.len(), 2);
    }

    #[test]
    fn fondo_ya_anclado_no_recoge_texto() {
        let mut bloques: Vec<(Bloque, f32)> = vec![
            forma(FormaNativa::Rectangulo, 100.0, 100.0, 200.0, 60.0, true, true, vec![]),
            parrafo("Texto del fondo", 130.0, 10.0),
        ];
        let fragmentos = vec![frag("Texto del fondo", 120.0, 130.0, 10.0, 100.0)];
        assert_eq!(recoger_texto_en_formas(&mut bloques, &fragmentos, 612.0), 0);
        assert_eq!(bloques.len(), 2);
    }

    #[test]
    fn fragmentos_que_no_coinciden_no_mueven() {
        // El párrafo dice otra cosa que los fragmentos de esa zona:
        // es texto de otra columna, no se mueve.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            forma(FormaNativa::Rectangulo, 100.0, 100.0, 200.0, 60.0, false, false, vec![]),
            parrafo("Otro texto", 130.0, 10.0),
        ];
        let fragmentos = vec![frag("Texto dentro", 120.0, 130.0, 10.0, 100.0)];
        assert_eq!(recoger_texto_en_formas(&mut bloques, &fragmentos, 612.0), 0);
        assert_eq!(bloques.len(), 2);
    }

    #[test]
    fn r49_panel_en_pagina_multicolumna_recoge_su_texto() {
        // (v0.67, R49) Página a dos columnas: a la misma baseline
        // del texto del panel (columna izquierda) hay texto de la
        // otra columna. Sin ventana, la igualdad exacta mezclaba
        // ambas columnas y el párrafo no se recogía aunque estaba
        // entero dentro de su panel.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            forma(FormaNativa::Rectangulo, 60.0, 100.0, 220.0, 60.0, false, false, vec![]),
            parrafo("Texto del panel", 130.0, 10.0),
        ];
        let fragmentos = vec![
            frag("Texto del panel", 80.0, 130.0, 10.0, 90.0),
            frag("otra columna", 340.0, 130.0, 10.0, 90.0),
        ];
        assert_eq!(recoger_texto_en_formas(&mut bloques, &fragmentos, 612.0), 1);
        assert_eq!(bloques.len(), 1, "queda solo el panel con su texto");
        assert_eq!(textos_en(&bloques[0].0), vec!["Texto del panel".to_string()]);
    }
}

#[cfg(test)]
mod pruebas_etiquetas_en_dibujos {
    use super::*;
    use crate::lineas::{Corrida, VertAlign};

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

    fn parrafo(texto: &str, y: f32, tam: f32) -> (Bloque, f32) {
        parrafo_fin(texto, y, y, tam, 0.0)
    }

    fn parrafo_fin(texto: &str, y: f32, fin_y: f32, tam: f32, paso: f32) -> (Bloque, f32) {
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
                linea_exacta_panel: false,
                fin: (fin_y, tam),
                paso_linea_pt: paso,
                borde_inferior: None,
            },
            y,
        )
    }

    fn dibujo(x: f32, y: f32, ancho: f32, alto: f32) -> (Bloque, f32) {
        (
            Bloque::Dibujo {
                medio: 0,
                x_pt: x,
                y_pt: y,
                ancho_pt: ancho,
                alto_pt: alto,
                anclado: false,
                ancla_parrafo: false,
                espacio_antes_pt: 0.0,
            },
            y,
        )
    }

    fn texto_cuadro(b: &Bloque) -> String {
        match b {
            Bloque::CuadroTexto { parrafos, .. } => parrafos
                .iter()
                .flat_map(|p| p.corridas.iter().map(|c| c.texto.as_str()))
                .collect::<Vec<_>>()
                .join(" "),
            _ => panic!("se esperaba un CuadroTexto"),
        }
    }

    #[test]
    fn r23_etiquetas_dentro_del_dibujo_se_anclan() {
        // (v0.62, R23) Dibujo 434×242 (Figure 3) con dos rótulos
        // de 6,6 pt dentro y un párrafo de cuerpo fuera: los rótulos
        // se vuelven cuadros anclados, el cuerpo queda en el flujo.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            dibujo(60.0, 80.0, 434.0, 242.0),
            parrafo("MinerU", 120.0, 6.6),
            parrafo("Mathpix", 140.0, 6.6),
            parrafo("Cuerpo fuera de la figura.", 400.0, 10.0),
        ];
        let fragmentos = vec![
            frag("MinerU", 150.0, 120.0, 6.6, 40.0),
            frag("Mathpix", 150.0, 140.0, 6.6, 45.0),
            frag("Cuerpo fuera de la figura.", 60.0, 400.0, 10.0, 150.0),
        ];
        assert_eq!(recoger_etiquetas_en_dibujos(&mut bloques, &fragmentos, &Config::default()), 2);
        assert_eq!(bloques.len(), 4, "dibujo + 2 cuadros + cuerpo");
        assert_eq!(texto_cuadro(&bloques[1].0), "MinerU");
        assert_eq!(texto_cuadro(&bloques[2].0), "Mathpix");
        if let Bloque::CuadroTexto {
            anclado,
            ancla_parrafo,
            sobre_foto,
            ..
        } = &bloques[1].0
        {
            assert!(*anclado && !*ancla_parrafo && *sobre_foto);
        } else {
            panic!("el segundo bloque debe ser CuadroTexto");
        }
        if let Bloque::Parrafo { corridas, .. } = &bloques[3].0 {
            let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
            assert_eq!(texto, "Cuerpo fuera de la figura.");
        } else {
            panic!("el último bloque debe ser el cuerpo en el flujo");
        }
    }

    #[test]
    fn r23_parrafo_de_cuerpo_no_se_recoge() {
        // (v0.62, R23) Un párrafo de cuerpo (10 pt) dentro de la
        // caja del dibujo NO es una etiqueta: queda en el flujo.
        let mut bloques: Vec<(Bloque, f32)> =
            vec![dibujo(60.0, 80.0, 434.0, 242.0), parrafo("Texto de cuerpo.", 120.0, 10.0)];
        let fragmentos = vec![frag("Texto de cuerpo.", 100.0, 120.0, 10.0, 100.0)];
        assert_eq!(recoger_etiquetas_en_dibujos(&mut bloques, &fragmentos, &Config::default()), 0);
        assert_eq!(bloques.len(), 2);
    }

    #[test]
    fn r23_dibujo_pequeno_no_recoge() {
        // (v0.62, R23) Un icono de 11×11 pt no recoge su rótulo:
        // el dibujo debe ser grande (≥80×40).
        let mut bloques: Vec<(Bloque, f32)> =
            vec![dibujo(100.0, 100.0, 11.0, 11.0), parrafo("Icono", 105.0, 6.6)];
        let fragmentos = vec![frag("Icono", 100.0, 105.0, 6.6, 25.0)];
        assert_eq!(recoger_etiquetas_en_dibujos(&mut bloques, &fragmentos, &Config::default()), 0);
        assert_eq!(bloques.len(), 2);
    }

    #[test]
    fn r23_pie_de_figura_no_se_recoge() {
        // (v0.62, R23) El pie («Figure 3. …») dentro de la caja no
        // es una etiqueta: queda en el flujo.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            dibujo(60.0, 80.0, 434.0, 242.0),
            parrafo("Figure 3. Overview.", 300.0, 8.0),
        ];
        let fragmentos = vec![frag("Figure 3. Overview.", 60.0, 300.0, 8.0, 120.0)];
        assert_eq!(recoger_etiquetas_en_dibujos(&mut bloques, &fragmentos, &Config::default()), 0);
        assert_eq!(bloques.len(), 2);
    }

    #[test]
    fn r23_parrafo_fundido_se_parte_por_renglon() {
        // (v0.62, R23) Un párrafo fundido de dos etiquetas en dos
        // renglones se emite como un cuadro por renglón (el P64 del
        // radar: varias etiquetas en un solo párrafo).
        let mut bloques: Vec<(Bloque, f32)> = vec![
            dibujo(60.0, 80.0, 434.0, 242.0),
            parrafo_fin("Label A Label B", 120.0, 140.0, 6.6, 20.0),
        ];
        let fragmentos = vec![
            frag("Label A", 100.0, 120.0, 6.6, 45.0),
            frag("Label B", 100.0, 140.0, 6.6, 45.0),
        ];
        assert_eq!(recoger_etiquetas_en_dibujos(&mut bloques, &fragmentos, &Config::default()), 2);
        assert_eq!(bloques.len(), 3, "dibujo + 2 cuadros");
        assert_eq!(texto_cuadro(&bloques[1].0), "Label A");
        assert_eq!(texto_cuadro(&bloques[2].0), "Label B");
    }

    #[test]
    fn r23b_etiquetas_en_un_renglon_llevan_espacio() {
        // (v0.62, R23b) Tres fragmentos de un mismo renglón con
        // hueco de palabra entre ellos se unen con espacio: sin él
        // salían como runs pegados y Word los dibujaba unidos
        // («ExamPapersSlides», P64 del radar). La concatenación
        // cruda de las corridas (sin unir con espacio) debe ser
        // el texto con sus espacios.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            dibujo(60.0, 80.0, 434.0, 242.0),
            parrafo_fin("Exam Papers Slides", 120.0, 120.0, 6.6, 0.0),
        ];
        let fragmentos = vec![
            frag("Exam", 100.0, 120.0, 6.6, 30.0),
            frag("Papers", 135.0, 120.0, 6.6, 35.0),
            frag("Slides", 175.0, 120.0, 6.6, 35.0),
        ];
        assert_eq!(recoger_etiquetas_en_dibujos(&mut bloques, &fragmentos, &Config::default()), 1);
        assert_eq!(bloques.len(), 2, "dibujo + 1 cuadro");
        if let Bloque::CuadroTexto { parrafos, .. } = &bloques[1].0 {
            let crudo: String = parrafos
                .iter()
                .flat_map(|p| p.corridas.iter().map(|c| c.texto.as_str()))
                .collect();
            assert_eq!(crudo, "Exam Papers Slides");
        } else {
            panic!("el segundo bloque debe ser CuadroTexto");
        }
    }

    #[test]
    fn r49_etiqueta_en_pagina_multicolumna_se_recoge() {
        // (v0.67, R49) Igual en R23: la etiqueta está entera en la
        // caja del dibujo (columna izquierda), pero a su baseline
        // hay texto de la otra columna; sin ventana la igualdad
        // exacta fallaba y la etiqueta quedaba suelta.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            dibujo(60.0, 80.0, 220.0, 180.0),
            parrafo("MinerU", 120.0, 6.6),
        ];
        let fragmentos = vec![
            frag("MinerU", 100.0, 120.0, 6.6, 40.0),
            frag("texto de la otra columna", 340.0, 120.0, 10.0, 150.0),
        ];
        assert_eq!(
            recoger_etiquetas_en_dibujos(&mut bloques, &fragmentos, &Config::default()),
            1
        );
        assert_eq!(bloques.len(), 2, "dibujo + 1 cuadro");
        assert_eq!(texto_cuadro(&bloques[1].0), "MinerU");
    }

    #[test]
    fn r51_identidad_sin_espacios_recoge_etiqueta() {
        // (v0.68, R51) El párrafo reconstruido une «image-url» y los
        // fragmentos traen «image - url»: misma secuencia de
        // caracteres, distinta colocación de espacios. La etiqueta
        // se recoge igual.
        let mut bloques: Vec<(Bloque, f32)> = vec![
            dibujo(60.0, 80.0, 434.0, 242.0),
            parrafo("<img src=\"image-url\">", 120.0, 5.2),
        ];
        let fragmentos = vec![
            frag("<img src=\"image", 100.0, 120.0, 5.2, 60.0),
            frag("-", 162.0, 120.0, 5.2, 4.0),
            frag("url\">", 168.0, 120.0, 5.2, 20.0),
        ];
        assert_eq!(
            recoger_etiquetas_en_dibujos(&mut bloques, &fragmentos, &Config::default()),
            1
        );
        assert_eq!(bloques.len(), 2, "dibujo + 1 cuadro");
    }

    #[test]
    fn r51_item_de_lista_se_ata_conservando_numeracion() {
        // (v0.68, R51) Ítem de lista dentro del dibujo: el marcador
        // «4.» viene en el fragmento y el párrafo no lo lleva (lo
        // genera Word). Se ata como cuadro con su lista y sin
        // duplicar el número en el texto.
        let (mut bloque, y) = parrafo("城市化问题", 120.0, 5.2);
        if let Bloque::Parrafo { lista, .. } = &mut bloque {
            *lista = Some(crate::documento_logico::Lista {
                num_id: 7,
                nivel: 0,
                inicios: [Some(4), None, None],
                sangria_texto_pt: -1.0,
                colgante_pt: -1.0,
                vineta: None,
            });
        }
        let mut bloques: Vec<(Bloque, f32)> = vec![dibujo(60.0, 80.0, 434.0, 242.0), (bloque, y)];
        let fragmentos = vec![frag("4. 城市化问题", 100.0, 120.0, 5.2, 60.0)];
        assert_eq!(
            recoger_etiquetas_en_dibujos(&mut bloques, &fragmentos, &Config::default()),
            1
        );
        assert_eq!(bloques.len(), 2, "dibujo + 1 cuadro");
        assert_eq!(texto_cuadro(&bloques[1].0), "城市化问题");
        if let Bloque::CuadroTexto { parrafos, .. } = &bloques[1].0 {
            let lista = parrafos[0].lista.expect("el cuadro conserva la lista");
            assert_eq!(lista.num_id, 7);
        } else {
            panic!("el segundo bloque debe ser CuadroTexto");
        }
    }

    fn caja_libre(x: f32, y: f32, ancho: f32, alto: f32) -> (Bloque, f32) {
        (
            Bloque::Forma {
                forma: crate::pdf_entrada::FormaNativa::Libre,
                x_pt: x,
                y_pt: y,
                ancho_pt: ancho,
                alto_pt: alto,
                grosor_pt: 1.0,
                color_trazo: (0, 0, 0),
                color_relleno: Some((255, 242, 204)),
                con_trazo: true,
                anclado: false,
                detras: false,
                ancla_parrafo: false,
                rect_original: None,
                polilineas: vec![vec![
                    (0.0, 0.0),
                    (ancho, 0.0),
                    (ancho, alto),
                    (0.0, alto),
                    (0.0, 0.0),
                ]],
                espacio_antes_pt: 0.0,
                texto_dentro: vec![],
                de_racimo: false,
            punteado: None,
            },
            y,
        )
    }

    /// (v0.72, R58) Nombre en párrafo del flujo dentro de una caja
    /// cerrada: pasa a texto de la propia forma (viaja con ella al
    /// repaginar) y el párrafo deja un espaciador de su altura.
    #[test]
    fn r58_nombre_en_parrafo_entra_en_su_caja() {
        let mut bloques: Vec<(Bloque, f32)> = vec![
            caja_libre(100.0, 100.0, 60.0, 20.0),
            parrafo("Bruno", 114.0, 10.0),
        ];
        let fragmentos = vec![frag("Bruno", 110.0, 114.0, 10.0, 40.0)];
        assert_eq!(recoger_nombres_en_cajas(&mut bloques, &fragmentos), 1);
        if let Bloque::Forma {
            texto_dentro,
            anclado,
            ancla_parrafo,
            ..
        } = &bloques[0].0
        {
            assert_eq!(texto_dentro.len(), 1);
            assert_eq!(texto_dentro[0].corridas[0].texto, "Bruno");
            assert!(*anclado && !*ancla_parrafo);
        } else {
            panic!("la caja debe seguir siendo Forma");
        }
        assert!(matches!(bloques[1].0, Bloque::Espaciador { .. }));
    }

    /// (v0.72, R58) Párrafo con dos nombres en fila, cada uno en su
    /// caja: se reparte por palabras y cada caja recibe el suyo.
    #[test]
    fn r58_parrafo_con_dos_nombres_se_reparte() {
        let mut bloques: Vec<(Bloque, f32)> = vec![
            caja_libre(100.0, 100.0, 60.0, 20.0),
            caja_libre(200.0, 100.0, 60.0, 20.0),
            parrafo("Ana Carla", 114.0, 10.0),
        ];
        let fragmentos = vec![
            frag("Ana", 105.0, 114.0, 10.0, 30.0),
            frag("Carla", 210.0, 114.0, 10.0, 40.0),
        ];
        assert_eq!(recoger_nombres_en_cajas(&mut bloques, &fragmentos), 2);
        for (i, esperado) in [(0usize, "Ana"), (1, "Carla")] {
            if let Bloque::Forma { texto_dentro, .. } = &bloques[i].0 {
                assert_eq!(texto_dentro[0].corridas[0].texto, esperado);
            } else {
                panic!("la caja debe seguir siendo Forma");
            }
        }
    }

    /// (v0.74, R68) Cadena de rótulos con flechas: cada nombre
    /// entra en su caja y las flechas quedan en el flujo (sin
    /// perder contenido).
    #[test]
    fn r68_cadena_con_flechas_reparte_nombres() {
        let mut bloques: Vec<(Bloque, f32)> = vec![
            caja_libre(100.0, 100.0, 60.0, 20.0),
            caja_libre(200.0, 100.0, 60.0, 20.0),
            caja_libre(300.0, 100.0, 60.0, 20.0),
            parrafo("Ana → Bruno → Carla", 114.0, 10.0),
        ];
        let fragmentos = vec![
            frag("Ana", 105.0, 114.0, 10.0, 30.0),
            frag("→", 170.0, 114.0, 10.0, 10.0),
            frag("Bruno", 205.0, 114.0, 10.0, 40.0),
            frag("→", 270.0, 114.0, 10.0, 10.0),
            frag("Carla", 305.0, 114.0, 10.0, 40.0),
        ];
        assert_eq!(recoger_nombres_en_cajas(&mut bloques, &fragmentos), 3);
        for (i, esperado) in [(0usize, "Ana"), (1, "Bruno"), (2, "Carla")] {
            if let Bloque::Forma { texto_dentro, .. } = &bloques[i].0 {
                assert_eq!(texto_dentro[0].corridas[0].texto, esperado);
            } else {
                panic!("la caja debe seguir siendo Forma");
            }
        }
        // Las flechas quedan como cuadros anclados en su sitio:
        // nada se pierde y el párrafo deja su espaciador.
        assert!(matches!(bloques[3].0, Bloque::Espaciador { .. }));
        let flechas: Vec<String> = bloques[4..]
            .iter()
            .filter_map(|(b, _)| match b {
                Bloque::CuadroTexto { parrafos, .. } => {
                    Some(parrafos[0].corridas[0].texto.clone())
                }
                _ => None,
            })
            .collect();
        assert_eq!(flechas, vec!["→".to_string(), "→".to_string()]);
    }

    /// (v0.72, R58) Texto que no cabe en la caja (más ancho que
    /// ella) no es su nombre: abstención, queda en el flujo.
    #[test]
    fn r58_texto_mas_ancho_que_la_caja_no_se_mueve() {
        let mut bloques: Vec<(Bloque, f32)> = vec![
            caja_libre(100.0, 100.0, 60.0, 20.0),
            parrafo("NombreMuyLargo", 114.0, 10.0),
        ];
        let fragmentos = vec![frag("NombreMuyLargo", 80.0, 114.0, 10.0, 100.0)];
        assert_eq!(recoger_nombres_en_cajas(&mut bloques, &fragmentos), 0);
        assert!(matches!(bloques[1].0, Bloque::Parrafo { .. }));
    }
}
