//! Reconstruccion paginas (v0.41, punto 5).
//!
//! Código movido sin cambios desde src/reconstruccion.rs; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use crate::config::Config;
use crate::pdf_entrada::{
    Degradado, Fragmento, LineaFina, PaginaExtraida, ReglaHorizontal, ReglaVertical, Relleno,
};

/// ¿Es esta página un pliego (dos páginas lado a lado, como la
/// portada+contraportada del Cosmos)? La página debe ser mucho más
/// ancha que alta Y mucho más ancha que la mediana del documento:
/// la segunda condición evita confundir una diapositiva apaisada
/// (evolución: 960×540) con un pliego.
pub(crate) fn es_pliego(pagina: &PaginaExtraida, mediana_ancho: f32) -> bool {
    (pagina.rotacion == 0 || pagina.rotacion == 180)
        && pagina.ancho_efectivo() > 1.5 * pagina.alto_efectivo()
        && pagina.ancho_efectivo() > 1.5 * mediana_ancho
}

/// Parte una página pliego en sus dos mitades verticales: la
/// contraportada (izquierda) y la portada (derecha). Ambas conservan
/// el número de página del PDF (es una sola página del PDF); los
/// contadores de la página se quedan en la primera mitad para que los
/// totales del reporte no se dupliquen. Las reglas, rellenos y líneas
/// que cruzan el lomo se recortan; lo demás se asigna por el centro
/// de su caja.
pub(crate) fn partir_pliego(pagina: &PaginaExtraida) -> (PaginaExtraida, PaginaExtraida) {
    let mitad = pagina.ancho_pt / 2.0;
    let mut izq = pagina.clone();
    let mut der = pagina.clone();
    izq.ancho_pt = mitad;
    der.ancho_pt = mitad;
    // (v0.40) Las mitades no se recortan por el CropBox de la hoja:
    // el pliego es una hoja visible partida en dos páginas y el
    // recorte de la hoja original no se traslada a las mitades (su
    // geometría ya está re-mapeada); sin esto, un pliego con
    // CropBox perdería contenido de una mitad.
    izq.cropbox = None;
    der.cropbox = None;
    // Contadores de la página: en la primera mitad, para no duplicar
    // los totales del reporte.
    der.contenido_oculto = 0;
    der.artefactos = Default::default();
    der.dibujos_agrupados = 0;
    der.racimos_dibujos = 0;
    der.texto_invisible = 0;
    der.glifos_sin_decodificar = 0;
    der.sombreados_aproximados = 0;
    der.modos_fusion = 0;
    der.mascaras_suavizado = 0;
    // El marcador interno y las imágenes fallidas se avisan una vez.
    der.destinos_enlace = Vec::new();
    der.imagenes_fallidas = Vec::new();
    // Fragmentos e imágenes: por el centro de su caja.
    let a_la_izquierda = |x: f32, w: f32| x + w / 2.0 < mitad;
    izq.fragmentos = pagina
        .fragmentos
        .iter()
        .filter(|f| a_la_izquierda(f.x, f.ancho))
        .cloned()
        .collect();
    der.fragmentos = pagina
        .fragmentos
        .iter()
        .filter(|f| !a_la_izquierda(f.x, f.ancho))
        .map(|f| {
            let mut f = f.clone();
            f.x -= mitad;
            f
        })
        .collect();
    izq.imagenes = pagina
        .imagenes
        .iter()
        .filter(|i| a_la_izquierda(i.x, i.ancho_pt))
        .cloned()
        .collect();
    der.imagenes = pagina
        .imagenes
        .iter()
        .filter(|i| !a_la_izquierda(i.x, i.ancho_pt))
        .map(|i| {
            let mut i = i.clone();
            i.x -= mitad;
            i
        })
        .collect();
    izq.tiene_imagen = !izq.imagenes.is_empty();
    der.tiene_imagen = !der.imagenes.is_empty();
    // Reglas horizontales y líneas finas: se recortan por el lomo.
    izq.reglas_horizontales = pagina
        .reglas_horizontales
        .iter()
        .filter_map(|r| {
            let x1 = r.x1.min(mitad);
            if x1 > r.x0 {
                Some(ReglaHorizontal { y: r.y, x0: r.x0, x1 , color: r.color, grosor_pt: r.grosor_pt })
            } else {
                None
            }
        })
        .collect();
    der.reglas_horizontales = pagina
        .reglas_horizontales
        .iter()
        .filter_map(|r| {
            if r.x1 <= mitad {
                return None;
            }
            let x0 = r.x0.max(mitad) - mitad;
            let x1 = r.x1 - mitad;
            if x1 > x0 {
                Some(ReglaHorizontal { y: r.y, x0, x1 , color: r.color, grosor_pt: r.grosor_pt })
            } else {
                None
            }
        })
        .collect();
    izq.lineas_finas = pagina
        .lineas_finas
        .iter()
        .filter_map(|l| {
            let x1 = l.x1.min(mitad);
            if x1 > l.x0 {
                Some(LineaFina {
                    x0: l.x0,
                    y: l.y,
                    x1,
                    grosor: l.grosor,
                    color: l.color,
                })
            } else {
                None
            }
        })
        .collect();
    der.lineas_finas = pagina
        .lineas_finas
        .iter()
        .filter_map(|l| {
            if l.x1 <= mitad {
                return None;
            }
            let x0 = l.x0.max(mitad) - mitad;
            let x1 = l.x1 - mitad;
            if x1 > x0 {
                Some(LineaFina {
                    x0,
                    y: l.y,
                    x1,
                    grosor: l.grosor,
                    color: l.color,
                })
            } else {
                None
            }
        })
        .collect();
    // Reglas verticales y dibujos: por el centro de su caja (las
    // polilíneas del dibujo son locales a su caja y los miembros de
    // un racimo se desplazan con ella: desplazar, no tocar x).
    izq.reglas_verticales = pagina
        .reglas_verticales
        .iter()
        .filter(|r| r.x < mitad)
        .cloned()
        .collect();
    der.reglas_verticales = pagina
        .reglas_verticales
        .iter()
        .filter(|r| r.x >= mitad)
        .map(|r| {
            let mut r = r.clone();
            r.x -= mitad;
            r
        })
        .collect();
    izq.dibujos = pagina
        .dibujos
        .iter()
        .filter(|d| a_la_izquierda(d.x, d.ancho_pt))
        .cloned()
        .collect();
    der.dibujos = pagina
        .dibujos
        .iter()
        .filter(|d| !a_la_izquierda(d.x, d.ancho_pt))
        .map(|d| {
            let mut d = d.clone();
            d.desplazar(-mitad, 0.0);
            d
        })
        .collect();
    // Rellenos y degradados: se recortan por el lomo.
    let recortar_x = |x0: f32, x1: f32, derecha: bool| -> Option<(f32, f32)> {
        if derecha {
            if x1 <= mitad {
                return None;
            }
            let a = x0.max(mitad) - mitad;
            let b = x1 - mitad;
            if b > a {
                Some((a, b))
            } else {
                None
            }
        } else {
            let b = x1.min(mitad);
            if b > x0 {
                Some((x0, b))
            } else {
                None
            }
        }
    };
    izq.rellenos = pagina
        .rellenos
        .iter()
        .filter_map(|r| {
            recortar_x(r.x0, r.x1, false).map(|(x0, x1)| Relleno {
                x0,
                y0: r.y0,
                x1,
                y1: r.y1,
                color: r.color,
                rect_original: None,
            })
        })
        .collect();
    der.rellenos = pagina
        .rellenos
        .iter()
        .filter_map(|r| {
            recortar_x(r.x0, r.x1, true).map(|(x0, x1)| Relleno {
                x0,
                y0: r.y0,
                x1,
                y1: r.y1,
                color: r.color,
                rect_original: None,
            })
        })
        .collect();
    izq.degradados = pagina
        .degradados
        .iter()
        .filter_map(|d| {
            recortar_x(d.x0, d.x1, false).map(|(x0, x1)| Degradado {
                x0,
                y0: d.y0,
                x1,
                y1: d.y1,
                color: d.color,
            })
        })
        .collect();
    der.degradados = pagina
        .degradados
        .iter()
        .filter_map(|d| {
            recortar_x(d.x0, d.x1, true).map(|(x0, x1)| Degradado {
                x0,
                y0: d.y0,
                x1,
                y1: d.y1,
                color: d.color,
            })
        })
        .collect();
    // Anotaciones: por el centro de su caja; los quads se desplazan.
    izq.anotaciones = pagina
        .anotaciones
        .iter()
        .filter(|a| (a.x0 + a.x1) / 2.0 < mitad)
        .cloned()
        .collect();
    der.anotaciones = pagina
        .anotaciones
        .iter()
        .filter(|a| (a.x0 + a.x1) / 2.0 >= mitad)
        .map(|a| {
            let mut a = a.clone();
            a.x0 -= mitad;
            a.x1 -= mitad;
            a.quads = a
                .quads
                .iter()
                .map(|q| (q.0 - mitad, q.1, q.2 - mitad, q.3))
                .collect();
            a
        })
        .collect();
    (izq, der)
}

/// Expande las páginas pliego del documento en sus dos mitades
/// (v0.32). Devuelve (páginas expandidas, pliegos partidos). La
/// mediana de anchos se calcula sobre las DEMÁS páginas (sin la
/// candidata): en un documento de una sola página la mediana sería
/// la propia página ancha y el pliego nunca se detectaría.
pub(crate) fn expandir_pliegos(paginas: &[PaginaExtraida]) -> (Vec<PaginaExtraida>, usize) {
    let mut salida: Vec<PaginaExtraida> = Vec::with_capacity(paginas.len());
    let mut partidos = 0;
    for (i, pagina) in paginas.iter().enumerate() {
        let mut anchos: Vec<f32> = paginas
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, p)| p.ancho_efectivo())
            .collect();
        anchos.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mediana = anchos.get(anchos.len() / 2).copied().unwrap_or(0.0);
        // Sin otras páginas con las que comparar no se puede
        // distinguir un pliego de una sola diapositiva ancha: no se parte.
        if !anchos.is_empty() && es_pliego(pagina, mediana) {
            let (izq, der) = partir_pliego(pagina);
            salida.push(izq);
            salida.push(der);
            partidos += 1;
        } else {
            salida.push(pagina.clone());
        }
    }
    (salida, partidos)
}

// Imposiciones (v0.33): dos tapas impuestas lado a lado en una franja
// horizontal dentro de una página vertical, con blanco arriba y abajo
// y el lomo entre ellas (la portada del Cosmos: MediaBox 612×792, la
// contraportada gris y la portada con la imagen Flammarion en una
// banda de 282 pt en medio de la hoja). La capacidad de partir
// pliegos anchos (v0.32) no se dispara aquí porque la página no es
// ancha: es vertical y la imposición vive dentro de ella.

/// Una imposición detectada: línea de corte, tira de lomo y banda.
pub(crate) struct Imposicion {
    /// Línea de corte (centro de la tira de lomo), en pt.
    pub(crate) lomo: f32,
    /// Tira de lomo (x0, x1).
    pub(crate) tira: (f32, f32),
    /// Banda de contenido (x0, y0, x1, y1).
    pub(crate) banda: (f32, f32, f32, f32),
}

/// ¿Es esta página una imposición? Condiciones, todas generales
/// (nada específico de un documento):
/// - página vertical (rotación 0 o 180, no pliego ancho);
/// - el contenido vive en una banda horizontal que ocupa menos del
///   75% del alto, con blanco arriba y abajo (más del 4% cada lado);
/// - hay una tira de lomo: un relleno vertical de 8–40 pt de ancho
///   que cubre al menos el 80% de la banda, con su centro en la
///   mitad central de la banda, y con texto girado dentro de ella
///   (el texto del lomo);
/// - hay contenido a ambos lados del lomo (al menos 2 elementos y
///   al menos el 15% del ancho de página a cada lado).
pub(crate) fn detectar_imposicion(pagina: &PaginaExtraida) -> Option<Imposicion> {
    if pagina.rotacion != 0 && pagina.rotacion != 180 {
        return None;
    }
    if pagina.ancho_efectivo() > pagina.alto_efectivo() {
        return None; // página ancha: eso es un pliego, no una imposición
    }
    let ancho = pagina.ancho_efectivo();
    let alto = pagina.alto_efectivo();
    // Caja del contenido: fragmentos, imágenes, rellenos, dibujos,
    // reglas y degradados (todo lo que pinta en la página).
    let mut bx0 = f32::INFINITY;
    let mut by0 = f32::INFINITY;
    let mut bx1 = f32::NEG_INFINITY;
    let mut by1 = f32::NEG_INFINITY;
    let mut mete = |x0: f32, y0: f32, x1: f32, y1: f32| {
        if x0 < bx0 {
            bx0 = x0;
        }
        if y0 < by0 {
            by0 = y0;
        }
        if x1 > bx1 {
            bx1 = x1;
        }
        if y1 > by1 {
            by1 = y1;
        }
    };
    for f in &pagina.fragmentos {
        if f.texto.trim().is_empty() {
            continue;
        }
        // El texto girado corre en y: su caja real es (x, y..y+ancho).
        if f.angulo.abs() > 1.0 {
            mete(f.x, f.y, f.x + f.tamano, f.y + f.ancho);
        } else {
            mete(f.x, f.y - f.tamano, f.x + f.ancho, f.y);
        }
    }
    for img in &pagina.imagenes {
        mete(img.x, img.y, img.x + img.ancho_pt, img.y + img.alto_pt);
    }
    for r in &pagina.rellenos {
        mete(r.x0, r.y0, r.x1, r.y1);
    }
    for d in &pagina.dibujos {
        mete(d.x, d.y, d.x + d.ancho_pt, d.y + d.alto_pt);
    }
    for r in &pagina.reglas_horizontales {
        mete(r.x0, r.y, r.x1, r.y);
    }
    for r in &pagina.reglas_verticales {
        mete(r.x, r.y0, r.x, r.y1);
    }
    for d in &pagina.degradados {
        mete(d.x0, d.y0, d.x1, d.y1);
    }
    if bx0 == f32::INFINITY {
        return None; // página vacía
    }
    let alto_banda = by1 - by0;
    if alto_banda >= 0.75 * alto {
        return None;
    }
    if by0 <= 0.04 * alto || by1 >= 0.96 * alto {
        return None;
    }
    // Tira de lomo: relleno vertical estrecho y alto, centrado en la
    // banda. Si hay varios, el más cercano al centro de la banda.
    let centro_banda = (bx0 + bx1) / 2.0;
    let mut tira: Option<(f32, f32)> = None;
    for r in &pagina.rellenos {
        let w = r.x1 - r.x0;
        let h = r.y1 - r.y0;
        if !(8.0..=40.0).contains(&w) || h < 0.8 * alto_banda {
            continue;
        }
        let centro = (r.x0 + r.x1) / 2.0;
        if (centro - centro_banda).abs() > 0.25 * (bx1 - bx0) {
            continue;
        }
        let mejor = match tira {
            Some((a, b)) => (centro - centro_banda).abs() < (((a + b) / 2.0) - centro_banda).abs(),
            None => true,
        };
        if mejor {
            tira = Some((r.x0, r.x1));
        }
    }
    let (tx0, tx1) = tira?;
    let lomo = (tx0 + tx1) / 2.0;
    // Texto girado dentro de la tira (el texto del lomo).
    let hay_texto_lomo = pagina.fragmentos.iter().any(|f| {
        !f.texto.trim().is_empty()
            && f.angulo.abs() > 1.0
            && f.x >= tx0 - 2.0
            && f.x <= tx1 + 2.0
    });
    if !hay_texto_lomo {
        return None;
    }
    // Contenido a ambos lados: al menos 2 elementos y al menos el
    // 15% del ancho de página a cada lado (fragmentos no girados e
    // imágenes).
    let mut n_izq = 0usize;
    let mut n_der = 0usize;
    let (mut x0_izq, mut x1_izq) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut x0_der, mut x1_der) = (f32::INFINITY, f32::NEG_INFINITY);
    for f in &pagina.fragmentos {
        if f.texto.trim().is_empty() || f.angulo.abs() > 1.0 {
            continue;
        }
        let cx = f.x + f.ancho / 2.0;
        if cx < lomo {
            n_izq += 1;
            x0_izq = x0_izq.min(f.x);
            x1_izq = x1_izq.max(f.x + f.ancho);
        } else {
            n_der += 1;
            x0_der = x0_der.min(f.x);
            x1_der = x1_der.max(f.x + f.ancho);
        }
    }
    for img in &pagina.imagenes {
        let cx = img.x + img.ancho_pt / 2.0;
        if cx < lomo {
            n_izq += 1;
            x0_izq = x0_izq.min(img.x);
            x1_izq = x1_izq.max(img.x + img.ancho_pt);
        } else {
            n_der += 1;
            x0_der = x0_der.min(img.x);
            x1_der = x1_der.max(img.x + img.ancho_pt);
        }
    }
    if n_izq < 2 || n_der < 2 {
        return None;
    }
    if x1_izq - x0_izq < 0.15 * ancho || x1_der - x0_der < 0.15 * ancho {
        return None;
    }
    Some(Imposicion {
        lomo,
        tira: (tx0, tx1),
        banda: (bx0, by0, bx1, by1),
    })
}

/// Parte una página con imposición en sus dos paneles verticales: la
/// contraportada (izquierda) y la portada (derecha). Cada panel es su
/// propia página del tamaño de la banda más un borde blanco de 2 pt;
/// las coordenadas se re-mapean a su panel (x e y). Ambas conservan
/// el número de página del PDF (es una sola página del PDF); los
/// contadores de la página se quedan en la primera mitad para que los
/// totales del reporte no se dupliquen. El texto girado del lomo se
/// descarta (está duplicado en la portada) y se devuelve cuántos
/// fragmentos se quitaron; los rellenos y reglas que cruzan el lomo
/// se recortan (la tira del lomo deja una franja de su color en el
/// borde interior de cada panel, como el lomo real). Devuelve
/// (izquierda, derecha, fragmentos del lomo descartados).
pub(crate) fn partir_imposicion(
    pagina: &PaginaExtraida,
    imp: &Imposicion,
) -> (PaginaExtraida, PaginaExtraida, usize) {
    // Borde blanco alrededor de cada panel, en pt.
    let b = 2.0;
    let (bx0, by0, bx1, by1) = imp.banda;
    let s = imp.lomo;
    let (tx0, tx1) = imp.tira;
    let mut izq = pagina.clone();
    let mut der = pagina.clone();
    izq.ancho_pt = (s - bx0) + 2.0 * b;
    der.ancho_pt = (bx1 - s) + 2.0 * b;
    izq.alto_pt = (by1 - by0) + 2.0 * b;
    der.alto_pt = izq.alto_pt;
    izq.es_panel_impuesto = true;
    der.es_panel_impuesto = true;
    // (v0.40) Los paneles no se recortan por el CropBox de la hoja:
    // la imposición recupera contenido oculto a propósito (la
    // contraportada del Cosmos queda entera fuera del CropBox de la
    // p. 1); cada panel es ya su propia página visible.
    izq.cropbox = None;
    der.cropbox = None;
    // La página partida ya no tiene fondo de página completa (sus
    // rellenos de panel se conservan como rellenos) ni texto girado
    // propio: el del lomo se descarta abajo.
    izq.fondo_pagina_completa = false;
    der.fondo_pagina_completa = false;
    // Contadores de la página: en la primera mitad, para no duplicar
    // los totales del reporte (igual que partir_pliego).
    der.contenido_oculto = 0;
    der.artefactos = Default::default();
    der.dibujos_agrupados = 0;
    der.racimos_dibujos = 0;
    der.texto_invisible = 0;
    der.glifos_sin_decodificar = 0;
    der.sombreados_aproximados = 0;
    der.modos_fusion = 0;
    der.mascaras_suavizado = 0;
    // El marcador interno y las imágenes fallidas se avisan una vez.
    der.destinos_enlace = Vec::new();
    der.imagenes_fallidas = Vec::new();
    // Desplazamientos a coordenadas de panel: el panel izquierdo
    // empieza en (bx0, by0) y el derecho en (lomo, by0), menos el
    // borde.
    let dx_izq = bx0 - b;
    let dx_der = s - b;
    let dy = by0 - b;
    // Texto del lomo: fragmentos girados dentro de la tira.
    // (v0.43, punto 6) No se descarta sin comprobar duplicación: un
    // fragmento del lomo se descarta solo si su texto normalizado
    // (minúsculas, sin espacios ni puntuación) aparece en el texto
    // horizontal de alguno de los dos paneles (está duplicado en la
    // portada); si no aparece, se conserva en el panel derecho (la
    // portada), donde reconstruir_rotados lo horizontaliza al final
    // de la página. Antes se descartaba todo el lomo por suposición
    // ("están duplicados en la portada") y se perdía texto que no
    // estaba duplicado. La duda juega a conservar: si el texto
    // horizontal no contiene el del lomo tal cual, el lomo se queda.
    let en_lomo = |f: &Fragmento| f.angulo.abs() > 1.0 && f.x >= tx0 - 2.0 && f.x <= tx1 + 2.0;
    let normalizar = |t: &str| -> String {
        t.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(|c| c.to_lowercase())
            .collect()
    };
    let texto_panel = |derecha: bool| -> String {
        let mut frags: Vec<&Fragmento> = pagina
            .fragmentos
            .iter()
            .filter(|f| {
                !en_lomo(f)
                    && !f.texto.trim().is_empty()
                    && f.angulo.abs() <= 1.0
                    && (if derecha {
                        !(f.x + f.ancho / 2.0 < s)
                    } else {
                        f.x + f.ancho / 2.0 < s
                    })
            })
            .collect();
        frags.sort_by(|a, b| {
            a.y.partial_cmp(&b.y)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
        });
        frags.iter().map(|f| normalizar(&f.texto)).collect()
    };
    let texto_izq = texto_panel(false);
    let texto_der = texto_panel(true);
    // (v0.43, punto 6) Duplicado = TODAS sus palabras distintivas
    // (≥4 letras) aparecen en el texto horizontal de alguno de los
    // dos paneles. No se exige que el texto entero sea una subcadena
    // contigua: los autores del lomo van en varios fragmentos
    // horizontales (uno por línea) y la subcadena contigua no se
    // encontraba aunque el texto estuviera duplicado; el fragmento
    // se conservaba por error y su párrafo no lo emitía el escritor
    // (el modelo quedaba con un párrafo más que el borrador y VERA
    // dejaba de ajustar párrafos). Las palabras cortas (un, al, de)
    // no cuentan: aparecen en cualquier parte.
    let es_duplicado = |f: &Fragmento| {
        let mut palabras: Vec<String> = f
            .texto
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 4)
            .map(|w| w.to_lowercase())
            .collect();
        if palabras.is_empty() {
            return false;
        }
        palabras.sort();
        palabras.dedup();
        palabras
            .iter()
            .all(|p| texto_izq.contains(p.as_str()) || texto_der.contains(p.as_str()))
    };
    let lomo_descartado = pagina
        .fragmentos
        .iter()
        .filter(|f| en_lomo(f) && es_duplicado(f))
        .count();
    let lomo_conservado: Vec<Fragmento> = pagina
        .fragmentos
        .iter()
        .filter(|f| en_lomo(f) && !es_duplicado(f))
        .map(|f| {
            let mut f = f.clone();
            f.x -= dx_der;
            f.y -= dy;
            f
        })
        .collect();
    // Fragmentos e imágenes: por el centro de su caja (el texto
    // girado fuera del lomo, si lo hay, por su x).
    let a_la_izquierda = |x: f32, w: f32, girado: bool| {
        if girado {
            x < s
        } else {
            x + w / 2.0 < s
        }
    };
    izq.fragmentos = pagina
        .fragmentos
        .iter()
        .filter(|f| !en_lomo(f) && a_la_izquierda(f.x, f.ancho, f.angulo.abs() > 1.0))
        .map(|f| {
            let mut f = f.clone();
            f.x -= dx_izq;
            f.y -= dy;
            f
        })
        .collect();
    der.fragmentos = pagina
        .fragmentos
        .iter()
        .filter(|f| !en_lomo(f) && !a_la_izquierda(f.x, f.ancho, f.angulo.abs() > 1.0))
        .map(|f| {
            let mut f = f.clone();
            f.x -= dx_der;
            f.y -= dy;
            f
        })
        .chain(lomo_conservado.into_iter())
        .collect();
    izq.imagenes = pagina
        .imagenes
        .iter()
        .filter(|i| a_la_izquierda(i.x, i.ancho_pt, false))
        .map(|i| {
            let mut i = i.clone();
            i.x -= dx_izq;
            i.y -= dy;
            i
        })
        .collect();
    der.imagenes = pagina
        .imagenes
        .iter()
        .filter(|i| !a_la_izquierda(i.x, i.ancho_pt, false))
        .map(|i| {
            let mut i = i.clone();
            i.x -= dx_der;
            i.y -= dy;
            i
        })
        .collect();
    izq.tiene_imagen = !izq.imagenes.is_empty();
    der.tiene_imagen = !der.imagenes.is_empty();
    izq.texto_rotado = izq.fragmentos.iter().any(|f| f.angulo.abs() > 1.0);
    der.texto_rotado = der.fragmentos.iter().any(|f| f.angulo.abs() > 1.0);
    // Recorte a un panel: intersección con [x0, x1] × [by0, by1] y
    // desplazamiento a coordenadas de panel. None si no queda nada.
    let recortar = |x0: f32, y0: f32, x1: f32, y1: f32, derecha: bool| -> Option<(f32, f32, f32, f32)> {
        let (px0, px1) = if derecha { (s, bx1) } else { (bx0, s) };
        let a = x0.max(px0);
        let c = x1.min(px1);
        let d = y0.max(by0);
        let e = y1.min(by1);
        if c > a && e > d {
            let dx = if derecha { dx_der } else { dx_izq };
            Some((a - dx, d - dy, c - dx, e - dy))
        } else {
            None
        }
    };
    izq.rellenos = pagina
        .rellenos
        .iter()
        .filter_map(|r| {
            recortar(r.x0, r.y0, r.x1, r.y1, false).map(|(x0, y0, x1, y1)| Relleno {
                x0,
                y0,
                x1,
                y1,
                color: r.color,
                rect_original: None,
            })
        })
        .collect();
    der.rellenos = pagina
        .rellenos
        .iter()
        .filter_map(|r| {
            recortar(r.x0, r.y0, r.x1, r.y1, true).map(|(x0, y0, x1, y1)| Relleno {
                x0,
                y0,
                x1,
                y1,
                color: r.color,
                rect_original: None,
            })
        })
        .collect();
    izq.degradados = pagina
        .degradados
        .iter()
        .filter_map(|d| {
            recortar(d.x0, d.y0, d.x1, d.y1, false).map(|(x0, y0, x1, y1)| Degradado {
                x0,
                y0,
                x1,
                y1,
                color: d.color,
            })
        })
        .collect();
    der.degradados = pagina
        .degradados
        .iter()
        .filter_map(|d| {
            recortar(d.x0, d.y0, d.x1, d.y1, true).map(|(x0, y0, x1, y1)| Degradado {
                x0,
                y0,
                x1,
                y1,
                color: d.color,
            })
        })
        .collect();
    // Reglas horizontales y líneas finas: se recortan por el lomo y
    // por la banda (su y es un solo valor, así que el recorte de caja
    // no vale: se recorta solo en x y se exige que caigan en la banda).
    let recortar_horizontal = |x0: f32, y: f32, x1: f32, derecha: bool| -> Option<(f32, f32, f32)> {
        if y < by0 || y > by1 {
            return None;
        }
        let (px0, px1) = if derecha { (s, bx1) } else { (bx0, s) };
        let a = x0.max(px0);
        let c = x1.min(px1);
        if c > a {
            let dx = if derecha { dx_der } else { dx_izq };
            Some((a - dx, y - dy, c - dx))
        } else {
            None
        }
    };
    izq.reglas_horizontales = pagina
        .reglas_horizontales
        .iter()
        .filter_map(|r| {
            recortar_horizontal(r.x0, r.y, r.x1, false)
                .map(|(x0, y, x1)| ReglaHorizontal { y, x0, x1 , color: r.color, grosor_pt: r.grosor_pt })
        })
        .collect();
    der.reglas_horizontales = pagina
        .reglas_horizontales
        .iter()
        .filter_map(|r| {
            recortar_horizontal(r.x0, r.y, r.x1, true)
                .map(|(x0, y, x1)| ReglaHorizontal { y, x0, x1 , color: r.color, grosor_pt: r.grosor_pt })
        })
        .collect();
    izq.lineas_finas = pagina
        .lineas_finas
        .iter()
        .filter_map(|l| {
            recortar_horizontal(l.x0, l.y, l.x1, false).map(|(x0, y, x1)| LineaFina {
                x0,
                y,
                x1,
                grosor: l.grosor,
                color: l.color,
            })
        })
        .collect();
    der.lineas_finas = pagina
        .lineas_finas
        .iter()
        .filter_map(|l| {
            recortar_horizontal(l.x0, l.y, l.x1, true).map(|(x0, y, x1)| LineaFina {
                x0,
                y,
                x1,
                grosor: l.grosor,
                color: l.color,
            })
        })
        .collect();
    // Reglas verticales: por su x (la del lomo va a la derecha) y
    // recortadas en y a la banda.
    let recortar_vertical = |x: f32, y0: f32, y1: f32, derecha: bool| -> Option<(f32, f32, f32)> {
        let (px0, px1) = if derecha { (s, bx1) } else { (bx0, s) };
        if x < px0 || x > px1 {
            return None;
        }
        let d = y0.max(by0);
        let e = y1.min(by1);
        if e > d {
            let dx = if derecha { dx_der } else { dx_izq };
            Some((x - dx, d - dy, e - dy))
        } else {
            None
        }
    };
    izq.reglas_verticales = pagina
        .reglas_verticales
        .iter()
        .filter_map(|r| {
            if r.x >= s {
                return None;
            }
            recortar_vertical(r.x, r.y0, r.y1, false)
                .map(|(x, y0, y1)| ReglaVertical { x, y0, y1 , color: r.color, grosor_pt: r.grosor_pt })
        })
        .collect();
    der.reglas_verticales = pagina
        .reglas_verticales
        .iter()
        .filter_map(|r| {
            if r.x < s {
                return None;
            }
            recortar_vertical(r.x, r.y0, r.y1, true)
                .map(|(x, y0, y1)| ReglaVertical { x, y0, y1 , color: r.color, grosor_pt: r.grosor_pt })
        })
        .collect();
    // Dibujos: por el centro de su caja (las polilíneas del dibujo
    // son locales a su caja y los miembros de un racimo se desplazan
    // con ella: desplazar, no tocar x/y — mover solo la caja dejaba a
    // los miembros con sus coordenadas viejas y el raster del racimo
    // salía vacío, como la corona de la portada).
    izq.dibujos = pagina
        .dibujos
        .iter()
        .filter(|d| a_la_izquierda(d.x, d.ancho_pt, false))
        .map(|d| {
            let mut d = d.clone();
            d.desplazar(-dx_izq, -dy);
            d
        })
        .collect();
    der.dibujos = pagina
        .dibujos
        .iter()
        .filter(|d| !a_la_izquierda(d.x, d.ancho_pt, false))
        .map(|d| {
            let mut d = d.clone();
            d.desplazar(-dx_der, -dy);
            d
        })
        .collect();
    // (v0.33) Un relleno de panel llega dos veces: como Relleno (que
    // ya pinta el fondo de la sección en el encabezado, vía
    // fondo_color_pagina) y como DibujoVectorial (que saldría como
    // forma nativa EN LÍNEA y se comería toda la altura de flujo de
    // la página-panel: el texto se iría a la página siguiente). Se
    // quita el dibujo duplicado cuando su caja coincide con un
    // relleno que cubre al menos el 80% del panel (el fondo ya lo
    // pinta el encabezado); los dibujos pequeños no se tocan.
    let sin_duplicado_fondo = |dibujos: Vec<crate::pdf_entrada::DibujoVectorial>,
                               rellenos: &[Relleno],
                               panel_ancho: f32,
                               panel_alto: f32| {
        dibujos
            .into_iter()
            .filter(|d| {
                if d.forma != Some(crate::pdf_entrada::FormaNativa::Rectangulo) {
                    return true;
                }
                let (x0, y0, x1, y1) = (d.x, d.y, d.x + d.ancho_pt, d.y + d.alto_pt);
                if x1 - x0 < 0.8 * panel_ancho || y1 - y0 < 0.8 * panel_alto {
                    return true;
                }
                let duplicado = rellenos.iter().any(|r| {
                    (r.x0 - x0).abs() <= 2.0
                        && (r.y0 - y0).abs() <= 2.0
                        && (r.x1 - x1).abs() <= 2.0
                        && (r.y1 - y1).abs() <= 2.0
                });
                !duplicado
            })
            .collect()
    };
    izq.dibujos = sin_duplicado_fondo(
        std::mem::take(&mut izq.dibujos),
        &izq.rellenos,
        izq.ancho_pt,
        izq.alto_pt,
    );
    der.dibujos = sin_duplicado_fondo(
        std::mem::take(&mut der.dibujos),
        &der.rellenos,
        der.ancho_pt,
        der.alto_pt,
    );
    // Anotaciones: por el centro de su caja; los quads se desplazan.
    izq.anotaciones = pagina
        .anotaciones
        .iter()
        .filter(|a| (a.x0 + a.x1) / 2.0 < s)
        .map(|a| {
            let mut a = a.clone();
            a.x0 -= dx_izq;
            a.x1 -= dx_izq;
            a.y0 -= dy;
            a.y1 -= dy;
            a.quads = a
                .quads
                .iter()
                .map(|q| (q.0 - dx_izq, q.1 - dy, q.2 - dx_izq, q.3 - dy))
                .collect();
            a
        })
        .collect();
    der.anotaciones = pagina
        .anotaciones
        .iter()
        .filter(|a| (a.x0 + a.x1) / 2.0 >= s)
        .map(|a| {
            let mut a = a.clone();
            a.x0 -= dx_der;
            a.x1 -= dx_der;
            a.y0 -= dy;
            a.y1 -= dy;
            a.quads = a
                .quads
                .iter()
                .map(|q| (q.0 - dx_der, q.1 - dy, q.2 - dx_der, q.3 - dy))
                .collect();
            a
        })
        .collect();
    (izq, der, lomo_descartado)
}

/// Expande las páginas con imposición del documento en sus dos
/// paneles (v0.33). Devuelve (páginas expandidas, imposiciones
/// partidas, fragmentos de texto del lomo descartados).
pub(crate) fn expandir_imposiciones(paginas: &[PaginaExtraida]) -> (Vec<PaginaExtraida>, usize, usize) {
    let mut salida: Vec<PaginaExtraida> = Vec::with_capacity(paginas.len());
    let mut partidas = 0;
    let mut lomo = 0;
    for pagina in paginas {
        if let Some(imp) = detectar_imposicion(pagina) {
            let (izq, der, descartados) = partir_imposicion(pagina, &imp);
            salida.push(izq);
            salida.push(der);
            partidas += 1;
            lomo += descartados;
        } else {
            salida.push(pagina.clone());
        }
    }
    (salida, partidas, lomo)
}

/// Recorta la pintura de cada página a su CropBox (v0.40): se corre
/// después de partir pliegos e imposiciones, para que la detección
/// de esos partidos vea la hoja completa (la tira de lomo de la
/// portada del Cosmos es un relleno fuera del CropBox; recortar
/// antes la mataría y la portada no se partiría). Los paneles
/// partidos ya traen cropbox None y no se tocan. Todos los
/// detectores de abajo heredan la geometría ya recortada.
pub(crate) fn recortar_cropbox(paginas: &mut [PaginaExtraida], config: &Config) {
    for p in paginas.iter_mut() {
        crate::pdf_entrada::aplicar_cropbox(p, config);
    }
}

/// Páginas del PDF tras partir pliegos e imposiciones (v0.32/v0.33),
/// en el mismo orden que las ve la reconstrucción. La verificación
/// visual compara contra ESTA lista: el .docx tiene una página por
/// cada página expandida (la portada partida en dos paneles son dos
/// páginas del Word para una sola del PDF; ambas conservan el mismo
/// `numero`, así que la verificación las fusiona en una sola entrada).
pub fn paginas_expandidas(
    paginas: &[crate::pdf_entrada::PaginaExtraida],
    config: &Config,
) -> Vec<crate::pdf_entrada::PaginaExtraida> {
    let (mut paginas, _) = expandir_pliegos(paginas);
    let (paginas2, _, _) = expandir_imposiciones(&paginas);
    paginas = paginas2;
    // (v0.40) Mismo recorte que en reconstruir, para que la
    // verificación visual compare contra la geometría que lleva el
    // .docx.
    recortar_cropbox(&mut paginas, config);
    paginas
}
