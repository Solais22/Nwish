//! Rasterización de dibujos de vectores (trazados del PDF) a PNG con
//! transparencia, para incrustarlos como imagen en el .docx (v0.9).
//! El dibujo se traza sobre un lienzo transparente a 2× de escala
//! (144 ppp) con su grosor y color reales: el relleno se pinta primero
//! (regla de enrollado distinto de cero) y el trazo encima, con
//! uniones redondas y un píxel de suavizado en los bordes.
//! Solo se usa la biblioteca `png` (ya es dependencia del motor);
//! el rasterizador es código nuestro, sin dependencias nuevas.

use crate::config::Config;
use crate::pdf_entrada::DibujoVectorial;
use std::cmp::Ordering;
use std::error::Error;

// (v0.42) Los tres umbrales viven en `Config` (antes consts de este
// módulo): escala 2× = 144 ppp (la llave de 90×120 pt sale de
// 180×240 px y no se ve borrosa); lado máximo del lienzo en píxeles
// (un dibujo de página completa no debe disparar la memoria: se baja
// la escala hasta caber); fracción mínima de tinta para conservar un
// dibujo rasterizado (v0.21: las marcas de corte del Cosmos ocupan
// 0,02% de su caja; una llave real ~8%; una regla fina de página
// completa ~0,35%; una diagonal ~0,4%; el umbral 0,1% queda entre
// las marcas de corte y el dibujo real más tenue).

/// Rasteriza un dibujo a PNG RGBA con transparencia. Devuelve los
/// bytes del PNG, listos para ir a word/media/, o None si el dibujo
/// es casi vacío (tinta por debajo de `config.raster_min_tinta`): no
/// vale la pena emitirlo como imagen.
pub fn rasterizar_dibujo(
    d: &DibujoVectorial,
    config: &Config,
) -> Result<Option<Vec<u8>>, Box<dyn Error>> {
    // Racimo multicolor (v0.42, punto 1): cada miembro se pinta con
    // su propio color y grosor; el dibujo en sí solo aporta la caja
    // unión.
    if let Some(miembros) = &d.grupo_multicolor {
        return rasterizar_grupo(miembros, d.x, d.y, d.ancho_pt, d.alto_pt, config);
    }
    let mut escala = config.raster_escala;
    let lado_max = d.ancho_pt.max(d.alto_pt) * escala;
    if lado_max > config.raster_max_lado_px as f32 {
        escala = config.raster_max_lado_px as f32 / d.ancho_pt.max(d.alto_pt);
    }
    let ancho_px = ((d.ancho_pt * escala).ceil() as u32).max(1);
    let alto_px = ((d.alto_pt * escala).ceil() as u32).max(1);
    let mut lienzo = vec![0u8; (ancho_px * alto_px * 4) as usize];
    // Puntos en coordenadas de lienzo (píxeles, y hacia abajo).
    let puntos: Vec<Vec<(f32, f32)>> = d
        .polilineas
        .iter()
        .map(|p| {
            p.iter()
                .map(|(x, y)| (x * escala, y * escala))
                .collect()
        })
        .collect();
    pintar_trazado(
        &mut lienzo,
        ancho_px,
        alto_px,
        &puntos,
        d.color_trazo,
        d.grosor_pt,
        d.con_trazo,
        d.color_relleno,
        d.con_relleno,
        escala,
    );
    // Tinta: píxeles con alfa > 0. Un dibujo casi vacío no se emite
    // (ver `config.raster_min_tinta`): se descarta antes de codificar el PNG.
    let total = (ancho_px * alto_px) as usize;
    let tinta = lienzo.chunks_exact(4).filter(|px| px[3] > 0).count();
    if total > 0 && (tinta as f32 / total as f32) < config.raster_min_tinta {
        return Ok(None);
    }
    codificar_png_rgba(&lienzo, ancho_px, alto_px).map(Some)
}

/// Rasteriza un racimo multicolor (v0.42, punto 1): los miembros se
/// pintan cada uno con su pintura, desplazados a la caja unión
/// (x0, y0, ancho_pt, alto_pt). Misma escala (2×), mismo tope de
/// lienzo y mismo umbral de tinta que un dibujo solo. Un miembro que
/// sea a su vez un racimo denso (una sola pintura) se pinta con esa
/// pintura: sus polilíneas ya son locales de su caja y el
/// desplazamiento (m.x - x0, m.y - y0) las sitúa bien.
pub fn rasterizar_grupo(
    miembros: &[DibujoVectorial],
    x0: f32,
    y0: f32,
    ancho_pt: f32,
    alto_pt: f32,
    config: &Config,
) -> Result<Option<Vec<u8>>, Box<dyn Error>> {
    let (escala, ancho_px, alto_px, mut lienzo) = lienzo_para(
        ancho_pt,
        alto_pt,
        config.raster_escala,
        config.raster_max_lado_px,
    );
    for m in miembros {
        let puntos: Vec<Vec<(f32, f32)>> = m
            .polilineas
            .iter()
            .map(|p| {
                p.iter()
                    .map(|(x, y)| ((m.x + x - x0) * escala, (m.y + y - y0) * escala))
                    .collect()
            })
            .collect();
        pintar_trazado(
            &mut lienzo,
            ancho_px,
            alto_px,
            &puntos,
            m.color_trazo,
            m.grosor_pt,
            m.con_trazo,
            m.color_relleno,
            m.con_relleno,
            escala,
        );
    }
    if !tiene_tinta(&lienzo, ancho_px, alto_px, config.raster_min_tinta) {
        return Ok(None);
    }
    codificar_png_rgba(&lienzo, ancho_px, alto_px).map(Some)
}

/// Lienzo transparente para rasterizar una caja de (ancho_pt,
/// alto_pt): escala inicial (2× = 144 ppp), bajada hasta que el lado
/// mayor quepa en `max_lado_px`. Devuelve (escala, ancho_px, alto_px,
/// lienzo).
fn lienzo_para(
    ancho_pt: f32,
    alto_pt: f32,
    escala_inicial: f32,
    max_lado_px: u32,
) -> (f32, u32, u32, Vec<u8>) {
    let mut escala = escala_inicial;
    let lado_max = ancho_pt.max(alto_pt) * escala;
    if lado_max > max_lado_px as f32 {
        escala = max_lado_px as f32 / ancho_pt.max(alto_pt);
    }
    let ancho_px = ((ancho_pt * escala).ceil() as u32).max(1);
    let alto_px = ((alto_pt * escala).ceil() as u32).max(1);
    let lienzo = vec![0u8; (ancho_px * alto_px * 4) as usize];
    (escala, ancho_px, alto_px, lienzo)
}

/// True si el lienzo trae tinta suficiente (ver `min_tinta`):
/// píxeles con alfa > 0 por encima del umbral.
fn tiene_tinta(lienzo: &[u8], ancho_px: u32, alto_px: u32, min_tinta: f32) -> bool {
    let total = (ancho_px * alto_px) as usize;
    if total == 0 {
        return false;
    }
    let tinta = lienzo.chunks_exact(4).filter(|px| px[3] > 0).count();
    (tinta as f32 / total as f32) >= min_tinta
}

/// Pinta un trazado (polilíneas ya en píxeles de lienzo, y hacia
/// abajo) con su pintura: el relleno primero (regla de enrollado
/// distinto de cero) y el trazo encima, con uniones redondas y un
/// píxel de suavizado en los bordes. Es el núcleo que comparten
/// rasterizar_dibujo (un solo trazado) y rasterizar_grupo (un
/// trazado por miembro, cada uno con su pintura).
#[allow(clippy::too_many_arguments)]
fn pintar_trazado(
    lienzo: &mut [u8],
    ancho_px: u32,
    alto_px: u32,
    puntos: &[Vec<(f32, f32)>],
    color_trazo: (u8, u8, u8),
    grosor_pt: f32,
    con_trazo: bool,
    color_relleno: Option<(u8, u8, u8)>,
    con_relleno: bool,
    escala: f32,
) {
    // Relleno primero (si el trazado se pintó con relleno).
    if con_relleno {
        if let Some(color) = color_relleno {
            for poli in puntos {
                rellenar(lienzo, ancho_px, alto_px, poli, color);
            }
        }
    }
    // Trazo encima (solo si el trazado se pintó con trazo: un
    // trazado de solo relleno (f) NO lleva trazo; antes se le
    // inventaba un borde negro, v0.10): cada segmento con su grosor,
    // más un disco en cada vértice para la unión redonda (sin él, la
    // esquina exterior de una unión aguda quedaría hueca).
    if con_trazo {
        let mitad = (grosor_pt * escala / 2.0).max(0.5);
        for poli in puntos {
            for seg in poli.windows(2) {
                trazar_segmento(
                    lienzo, ancho_px, alto_px, seg[0], seg[1], mitad, color_trazo,
                );
            }
            for p in poli {
                disco(lienzo, ancho_px, alto_px, *p, mitad, color_trazo);
            }
        }
    }
}

/// PNG RGBA (8 bits por canal) a partir de píxeles en fila.
fn codificar_png_rgba(rgba: &[u8], ancho: u32, alto: u32) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut buf = Vec::new();
    let mut codificador = png::Encoder::new(&mut buf, ancho, alto);
    codificador.set_color(png::ColorType::Rgba);
    codificador.set_depth(png::BitDepth::Eight);
    let mut escritor = codificador.write_header()?;
    escritor.write_image_data(rgba)?;
    escritor.finish()?;
    Ok(buf)
}

/// Mezcla un color (opaco) sobre un píxel con una cobertura `alfa`
/// (0.0-1.0): composición fuente-sobre-destino.
fn mezclar(
    lienzo: &mut [u8],
    ancho: u32,
    alto: u32,
    px: i32,
    py: i32,
    color: (u8, u8, u8),
    alfa: f32,
) {
    if px < 0 || py < 0 {
        return;
    }
    let (px, py) = (px as u32, py as u32);
    if px >= ancho || py >= alto {
        return;
    }
    let i = ((py * ancho + px) * 4) as usize;
    let (dr, dg, db, da) = (
        lienzo[i] as f32,
        lienzo[i + 1] as f32,
        lienzo[i + 2] as f32,
        lienzo[i + 3] as f32 / 255.0,
    );
    let a = alfa.clamp(0.0, 1.0);
    let na = a + da * (1.0 - a);
    if na <= 0.0 {
        return;
    }
    lienzo[i] = ((color.0 as f32 * a + dr * da * (1.0 - a)) / na).round() as u8;
    lienzo[i + 1] = ((color.1 as f32 * a + dg * da * (1.0 - a)) / na).round() as u8;
    lienzo[i + 2] = ((color.2 as f32 * a + db * da * (1.0 - a)) / na).round() as u8;
    lienzo[i + 3] = (na * 255.0).round() as u8;
}

/// Distancia de un punto a un segmento (en píxeles).
fn distancia_a_segmento(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let l2 = vx * vx + vy * vy;
    let t = if l2 <= 0.0 {
        0.0
    } else {
        (((px - a.0) * vx + (py - a.1) * vy) / l2).clamp(0.0, 1.0)
    };
    let (cx, cy) = (a.0 + t * vx, a.1 + t * vy);
    ((px - cx) * (px - cx) + (py - cy) * (py - cy)).sqrt()
}

/// Traza un segmento grueso: cada píxel a menos de `mitad + 0.5` del
/// eje recibe cobertura (1 px de suavizado en el borde).
fn trazar_segmento(
    lienzo: &mut [u8],
    ancho: u32,
    alto: u32,
    a: (f32, f32),
    b: (f32, f32),
    mitad: f32,
    color: (u8, u8, u8),
) {
    let r = mitad + 1.0;
    let x0 = (a.0.min(b.0) - r).floor() as i32;
    let x1 = (a.0.max(b.0) + r).ceil() as i32;
    let y0 = (a.1.min(b.1) - r).floor() as i32;
    let y1 = (a.1.max(b.1) + r).ceil() as i32;
    for py in y0.max(0)..=y1.min(alto as i32 - 1) {
        for px in x0.max(0)..=x1.min(ancho as i32 - 1) {
            let d = distancia_a_segmento(px as f32 + 0.5, py as f32 + 0.5, a, b);
            if d < mitad + 0.5 {
                let alfa = (mitad + 0.5 - d).clamp(0.0, 1.0);
                mezclar(lienzo, ancho, alto, px, py, color, alfa);
            }
        }
    }
}

/// Disco relleno (unión redonda en un vértice, o extremo redondo).
fn disco(
    lienzo: &mut [u8],
    ancho: u32,
    alto: u32,
    c: (f32, f32),
    radio: f32,
    color: (u8, u8, u8),
) {
    let x0 = (c.0 - radio - 1.0).floor() as i32;
    let x1 = (c.0 + radio + 1.0).ceil() as i32;
    let y0 = (c.1 - radio - 1.0).floor() as i32;
    let y1 = (c.1 + radio + 1.0).ceil() as i32;
    for py in y0.max(0)..=y1.min(alto as i32 - 1) {
        for px in x0.max(0)..=x1.min(ancho as i32 - 1) {
            let dx = px as f32 + 0.5 - c.0;
            let dy = py as f32 + 0.5 - c.1;
            let d = (dx * dx + dy * dy).sqrt();
            if d < radio + 0.5 {
                let alfa = (radio + 0.5 - d).clamp(0.0, 1.0);
                mezclar(lienzo, ancho, alto, px, py, color, alfa);
            }
        }
    }
}

/// Rellena un polígono (regla de enrollado distinto de cero) con un
/// color opaco. El polígono se cierra solo si no lo está. Las aristas
/// horizontales no cruzan ninguna línea de barrido y no se cuentan.
fn rellenar(
    lienzo: &mut [u8],
    ancho: u32,
    alto: u32,
    puntos: &[(f32, f32)],
    color: (u8, u8, u8),
) {
    let n = puntos.len();
    if n < 3 {
        return;
    }
    let y_min = puntos
        .iter()
        .map(|p| p.1)
        .fold(f32::INFINITY, f32::min)
        .floor() as i32;
    let y_max = puntos
        .iter()
        .map(|p| p.1)
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil() as i32;
    for sy in y_min.max(0)..=y_max.min(alto as i32 - 1) {
        let yc = sy as f32 + 0.5;
        // Cruces de la línea de barrido con las aristas, con su
        // enrollado (+1 si la arista baja, -1 si sube, en y hacia abajo).
        let mut cruces: Vec<(f32, i32)> = Vec::new();
        for i in 0..n {
            let (x0, y0) = puntos[i];
            let (x1, y1) = puntos[(i + 1) % n];
            if (y0 <= yc && y1 > yc) || (y1 <= yc && y0 > yc) {
                let x = x0 + (yc - y0) * (x1 - x0) / (y1 - y0);
                cruces.push((x, if y1 > y0 { 1 } else { -1 }));
            }
        }
        cruces.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal));
        let mut enrollado = 0i32;
        let mut inicio: Option<f32> = None;
        for (x, w) in &cruces {
            let antes = enrollado;
            enrollado += *w;
            if antes == 0 && enrollado != 0 {
                inicio = Some(*x);
            } else if antes != 0 && enrollado == 0 {
                if let Some(x0) = inicio {
                    let xa = x0.ceil() as i32;
                    let xb = x.floor() as i32;
                    for px in xa.max(0)..=xb.min(ancho as i32 - 1) {
                        mezclar(lienzo, ancho, alto, px, sy, color, 1.0);
                    }
                }
                inicio = None;
            }
        }
    }
}

#[cfg(test)]
mod pruebas_raster {
    use super::*;

    fn cuadrado(x: f32, y: f32, lado: f32, relleno: (u8, u8, u8), orden: u32) -> DibujoVectorial {
        DibujoVectorial {
            x,
            y,
            ancho_pt: lado,
            alto_pt: lado,
            color_trazo: (0, 0, 0),
            grosor_pt: 0.25,
            con_trazo: false,
            color_relleno: Some(relleno),
            con_relleno: true,
            forma: None,
            polilineas: vec![vec![
                (0.0, 0.0),
                (lado, 0.0),
                (lado, lado),
                (0.0, lado),
                (0.0, 0.0),
            ]],
            orden,
            rect_original: None,
            grupo_multicolor: None,
            de_racimo: false,
        punteado: None,
        }
    }

    #[test]
    fn grupo_multicolor_pinta_cada_color() {
        // Dos cuadrados de 10 pt lado a lado: rojo a la izquierda,
        // azul a la derecha. El PNG debe traer ambos colores en su
        // sitio (escala 2x: 40x20 px).
        let rojo = cuadrado(0.0, 0.0, 10.0, (255, 0, 0), 0);
        let azul = cuadrado(10.0, 0.0, 10.0, (0, 0, 255), 1);
        let grupo = DibujoVectorial {
            x: 0.0,
            y: 0.0,
            ancho_pt: 20.0,
            alto_pt: 10.0,
            color_trazo: (255, 0, 0),
            grosor_pt: 0.25,
            con_trazo: false,
            color_relleno: Some((255, 0, 0)),
            con_relleno: true,
            forma: None,
            polilineas: vec![],
            orden: 0,
            rect_original: None,
            grupo_multicolor: Some(vec![rojo, azul]),
            de_racimo: false,
        punteado: None,
        };
        let png = rasterizar_dibujo(&grupo, &Config::default()).unwrap().expect("el grupo debe rasterizar");
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!((img.width(), img.height()), (40, 20));
        // Centro de la mitad izquierda (x=10 px) y derecha (x=30 px).
        let izq = img.get_pixel(10, 10);
        let der = img.get_pixel(30, 10);
        assert_eq!((izq[0], izq[1], izq[2], izq[3]), (255, 0, 0, 255));
        assert_eq!((der[0], der[1], der[2], der[3]), (0, 0, 255, 255));
    }

    #[test]
    fn dibujo_solo_sigue_igual() {
        // Un cuadrado relleno de 10 pt: mismo resultado que antes
        // del refactor (40x20 px no; 20x20 px, centro rojo).
        let d = cuadrado(0.0, 0.0, 10.0, (255, 0, 0), 0);
        let png = rasterizar_dibujo(&d, &Config::default()).unwrap().expect("debe rasterizar");
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!((img.width(), img.height()), (20, 20));
        let centro = img.get_pixel(10, 10);
        assert_eq!((centro[0], centro[1], centro[2], centro[3]), (255, 0, 0, 255));
    }
}

#[cfg(test)]
mod pruebas_logos_reales {
    use super::*;

    fn leer_cosmos() -> Option<crate::pdf_entrada_formularios::PdfLeido> {
        let ruta = crate::ruta_cosmos_prueba()?;
        let bytes = std::fs::read(&ruta).ok()?;
        crate::pdf_entrada_cifrado::leer_pdf(&bytes).ok()
    }

    /// Regresión v0.42, punto 1: la corona del CSIC de la portada
    /// (PDF p. 1) forma racimo multicolor, pero al partir la portada
    /// su PNG no llegaba al .docx: al partir la página (pliego y/o
    /// imposición) se movía solo la caja del racimo y sus miembros
    /// quedaban con sus coordenadas viejas, así que el raster salía
    /// vacío y el dibujo se descartaba en silencio. Tras el arreglo
    /// (desplazar mueve caja y miembros), el racimo de cada panel
    /// rasteriza y sus miembros quedan dentro de su caja. El test
    /// sigue la misma cadena que la reconstrucción
    /// (paginas_expandidas: pliegos, imposiciones y CropBox).
    #[test]
    fn racimo_corona_sobrevive_a_partir_imposicion() {
        let Some(pdf) = leer_cosmos() else {
            eprintln!("salto: NWISH_COSMOS_PDF no apunta a un Cosmos válido");
            return;
        };
        let paneles = crate::reconstruccion_paginas::paginas_expandidas(&pdf.paginas, &Config::default());
        let mut vistos = 0;
        for panel in &paneles {
            if panel.numero != 1 {
                continue;
            }
            for d in &panel.dibujos {
                let Some(miembros) = &d.grupo_multicolor else {
                    continue;
                };
                vistos += 1;
                // Invariante del racimo: cada miembro vive dentro de
                // la caja del racimo, en las mismas coordenadas.
                for m in miembros {
                    assert!(
                        m.x >= d.x - 0.01
                            && m.y >= d.y - 0.01
                            && m.x + m.ancho_pt <= d.x + d.ancho_pt + 0.01
                            && m.y + m.alto_pt <= d.y + d.alto_pt + 0.01,
                        "miembro fuera de la caja del racimo: miembro ({:.1},{:.1} {:.1}x{:.1}) racimo ({:.1},{:.1} {:.1}x{:.1})",
                        m.x, m.y, m.ancho_pt, m.alto_pt, d.x, d.y, d.ancho_pt, d.alto_pt
                    );
                }
                let png = rasterizar_dibujo(d, &Config::default())
                    .expect("el raster no debe fallar")
                    .expect("el racimo partido debe rasterizar con tinta");
                assert!(png.len() > 1000, "PNG sospechosamente pequeño: {}", png.len());
            }
        }
        assert_eq!(vistos, 1, "la corona debe aparecer en un solo panel");
    }

    /// Inventario v0.42, punto 1: en todo el Cosmos solo hay dos
    /// racimos multicolor (la corona y el escudo) y ambos rasterizan
    /// a una sola imagen. Si aparece un tercero, la regla se está
    /// tragando algo que no es un logo y hay que revisar los umbrales.
    #[test]
    fn todos_los_racimos_logo_rasterizan() {
        let Some(pdf) = leer_cosmos() else {
            eprintln!("salto: NWISH_COSMOS_PDF no apunta a un Cosmos válido");
            return;
        };
        let mut total = 0usize;
        for pag in &pdf.paginas {
            for d in &pag.dibujos {
                if let Some(miembros) = &d.grupo_multicolor {
                    total += 1;
                    eprintln!(
                        "LOGO p.{} x={:.1} y={:.1} w={:.1} h={:.1} miembros={}",
                        pag.numero, d.x, d.y, d.ancho_pt, d.alto_pt, miembros.len()
                    );
                    let png = rasterizar_dibujo(d, &Config::default())
                        .expect("el raster no debe fallar")
                        .expect("todo racimo logo debe rasterizar con tinta");
                    assert!(png.len() > 500);
                }
            }
        }
        assert_eq!(total, 2, "en el Cosmos debe haber 2 racimos logo");
    }
}
