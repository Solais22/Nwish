//! Escritura del PDF: toma las páginas diseñadas y las dibuja con
//! printpdf (texto moldeado con kerning y ligaduras, tablas con
//! bordes y sombreado, imágenes, formas, notas al pie, encabezados
//! y pies), incrustando las fuentes.

use crate::diseno::{FormaDisenada, ImagenDisenada, Linea, PaginaDisenada, Palabra, TablaDisenada};
use crate::fuentes::{mm_a_pt, pt_a_mm, Fuentes};
use crate::modelo::{Borde, Documento, TipoForma};
use printpdf::lopdf::content::Operation;
use printpdf::lopdf::{Object, StringFormat};
use printpdf::path::{PaintMode, WindingOrder};
use printpdf::{
    Color, Image, ImageTransform, Line, Mm, PdfDocument, Point, Pt, Rect, Rgb,
};
use std::collections::HashMap;
use std::error::Error;

/// Fuentes incrustadas en el PDF, con caché perezosa: solo se
/// incrusta cada variante (familia, negrita, cursiva) que de verdad
/// se usa en el documento.
struct FuentesPdf<'a> {
    pdf: &'a printpdf::PdfDocumentReference,
    fuentes: &'a Fuentes,
    cache: HashMap<(String, bool, bool), printpdf::IndirectFontRef>,
}

impl<'a> FuentesPdf<'a> {
    fn fuente(
        &mut self,
        familia: &str,
        negrita: bool,
        cursiva: bool,
    ) -> Result<&printpdf::IndirectFontRef, Box<dyn Error>> {
        let clave = (self.fuentes.clave(familia), negrita, cursiva);
        if !self.cache.contains_key(&clave) {
            let bytes = self.fuentes.bytes(&clave.0, negrita, cursiva).to_vec();
            let incrustada = self.pdf.add_external_font(bytes.as_slice())?;
            self.cache.insert(clave.clone(), incrustada);
        }
        Ok(self.cache.get(&clave).unwrap())
    }
}

/// Escribe las páginas diseñadas en un PDF (bytes).
pub fn escribir_pdf(
    paginas: &[PaginaDisenada],
    _documento: &Documento,
    fuentes: &Fuentes,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let primera = paginas.first().ok_or("documento sin páginas")?;
    let (pdf, pagina1, capa1) = PdfDocument::new(
        "Nwish",
        Mm(primera.ancho_mm),
        Mm(primera.alto_mm),
        "Capa 1",
    );

    // Fuentes incrustadas bajo demanda, según las familias que
    // pidan las palabras del documento.
    let mut fp = FuentesPdf {
        pdf: &pdf,
        fuentes,
        cache: HashMap::new(),
    };

    // Primera página (ya creada) + el resto.
    let mut paginas_pdf = vec![(pagina1, capa1)];
    for p in &paginas[1..] {
        paginas_pdf.push(pdf.add_page(Mm(p.ancho_mm), Mm(p.alto_mm), "Capa 1"));
    }

    for (disenada, (pag, capa)) in paginas.iter().zip(paginas_pdf.iter()) {
        let capa_ref = pdf.get_page(*pag).get_layer(*capa);
        dibujar_pagina(&capa_ref, disenada, fuentes, &mut fp)?;
    }

    Ok(pdf.save_to_bytes()?)
}

/// Dibuja una página: encabezado, cuerpo (texto, tablas, imágenes,
/// formas), notas al pie y pie.
fn dibujar_pagina(
    capa: &printpdf::PdfLayerReference,
    pagina: &PaginaDisenada,
    fuentes: &Fuentes,
    fp: &mut FuentesPdf,
) -> Result<(), Box<dyn Error>> {
    // Encabezado y pie, con sus números de página ya resueltos.
    dibujar_lineas(capa, &pagina.encabezado, pagina, fuentes, fp)?;
    for tabla in &pagina.tablas {
        dibujar_tabla(capa, tabla, pagina, fuentes, fp)?;
    }
    dibujar_lineas(capa, &pagina.lineas, pagina, fuentes, fp)?;
    for img in &pagina.imagenes {
        dibujar_imagen(capa, img, pagina)?;
    }
    for forma in &pagina.formas {
        dibujar_forma(capa, forma, pagina, fuentes, fp)?;
    }
    // Notas al pie: regla de separación y su texto.
    if let Some(y_sep) = pagina.separador_notas_y_mm {
        let x_sep = pagina
            .notas_pie
            .first()
            .and_then(|l| l.palabras.first())
            .map(|p| p.x_mm)
            .unwrap_or(0.0);
        let borde = Borde {
            ancho_pt: 0.5,
            color: None,
        };
        dibujar_borde_h(
            capa,
            &Some(borde),
            x_sep,
            x_sep + 50.0,
            mm_a_pt(pagina.alto_mm - y_sep),
        );
        dibujar_lineas(capa, &pagina.notas_pie, pagina, fuentes, fp)?;
    }
    dibujar_lineas(capa, &pagina.pie, pagina, fuentes, fp)?;
    Ok(())
}

/// Dibuja los renglones de una lista, palabra por palabra, con su
/// color, negrita, cursiva y familia; después dibuja los subrayados.
fn dibujar_lineas(
    capa: &printpdf::PdfLayerReference,
    lineas: &[Linea],
    pagina: &PaginaDisenada,
    fuentes: &Fuentes,
    fp: &mut FuentesPdf,
) -> Result<(), Box<dyn Error>> {
    for linea in lineas {
        for palabra in &linea.palabras {
            let fuente = fp.fuente(&palabra.fuente, palabra.negrita, palabra.cursiva)?;
            // Color de la palabra; negro si no trae.
            let (r, g, b) = color_rgb(&palabra.color);
            capa.set_fill_color(Color::Rgb(Rgb::new(r, g, b, None)));
            // En PDF el origen está abajo a la izquierda: la línea
            // base es la parte superior del renglón menos el ascenso.
            let ascenso = pt_a_mm(fuentes.ascenso_pt(
                &palabra.fuente,
                palabra.negrita,
                palabra.cursiva,
                palabra.tamano_pt,
            ));
            let y_base = pagina.alto_mm - linea.y_mm - ascenso;
            dibujar_palabra_moldeada(capa, fuentes, palabra, fuente, y_base);
        }
        dibujar_subrayados(capa, linea, pagina, fuentes);
    }
    Ok(())
}

/// Dibuja los subrayados de un renglón: grupos de palabras
/// subrayadas seguidas (mismo color) con una sola línea de punta a
/// punta, así el hueco entre palabras del mismo run también queda
/// subrayado, como en Word. La posición y el grosor salen de las
/// métricas de la fuente.
fn dibujar_subrayados(
    capa: &printpdf::PdfLayerReference,
    linea: &Linea,
    pagina: &PaginaDisenada,
    fuentes: &Fuentes,
) {
    let mut i = 0;
    while i < linea.palabras.len() {
        if !linea.palabras[i].subrayado {
            i += 1;
            continue;
        }
        let primera = &linea.palabras[i];
        let color = primera.color.clone();
        let mut j = i;
        while j + 1 < linea.palabras.len()
            && linea.palabras[j + 1].subrayado
            && linea.palabras[j + 1].color == color
        {
            j += 1;
        }
        let ultima = &linea.palabras[j];
        let (pos_pt, grosor_pt) = fuentes.subrayado_pt(
            &primera.fuente,
            primera.negrita,
            primera.cursiva,
            primera.tamano_pt,
        );
        let ascenso = pt_a_mm(fuentes.ascenso_pt(
            &primera.fuente,
            primera.negrita,
            primera.cursiva,
            primera.tamano_pt,
        ));
        let y_base_pt = mm_a_pt(pagina.alto_mm - linea.y_mm - ascenso);
        let y_sub_pt = y_base_pt + pos_pt;
        let (r, g, b) = color_rgb(&color);
        capa.set_outline_color(Color::Rgb(Rgb::new(r, g, b, None)));
        capa.set_outline_thickness(grosor_pt);
        capa.add_line(Line {
            points: vec![
                (
                    Point {
                        x: Pt(mm_a_pt(primera.x_mm)),
                        y: Pt(y_sub_pt),
                    },
                    false,
                ),
                (
                    Point {
                        x: Pt(mm_a_pt(ultima.x_mm + ultima.ancho_mm)),
                        y: Pt(y_sub_pt),
                    },
                    false,
                ),
            ],
            is_closed: false,
        });
        i = j + 1;
    }
}

/// Dibuja una palabra con sus glifos moldeados (kerning y
/// ligaduras): una operación TJ con los ajustes de avance que pide
/// el moldeado. Los glifos van como códigos de 2 bytes (sus ids),
/// igual que hace printpdf, así el subconjunto de la fuente los
/// incluye y los remapea al guardar. Si algún glifo lleva
/// desplazamiento vertical (marcas), se dibuja glifo a glifo con
/// su propia matriz de texto.
fn dibujar_palabra_moldeada(
    capa: &printpdf::PdfLayerReference,
    fuentes: &Fuentes,
    palabra: &Palabra,
    fuente: &printpdf::IndirectFontRef,
    y_base_mm: f32,
) {
    let glifos = fuentes.moldear(
        &palabra.fuente,
        &palabra.texto,
        palabra.negrita,
        palabra.cursiva,
        palabra.tamano_pt,
    );
    if glifos.is_empty() {
        return;
    }
    let tam = palabra.tamano_pt;
    let con_desp_y = glifos.iter().any(|g| g.despl_y_pt.abs() > 0.001);
    capa.begin_text_section();
    capa.set_font(fuente, tam);
    if con_desp_y {
        // Glifo a glifo, cada uno con su matriz de texto.
        let mut x = palabra.x_mm;
        for g in &glifos {
            capa.add_operation(Operation::new(
                "Tm",
                vec![
                    Object::Real(1.0),
                    Object::Real(0.0),
                    Object::Real(0.0),
                    Object::Real(1.0),
                    Object::Real(mm_a_pt(x + g.despl_x_pt)),
                    Object::Real(mm_a_pt(y_base_mm + g.despl_y_pt)),
                ],
            ));
            capa.add_operation(Operation::new(
                "Tj",
                vec![Object::String(
                    vec![(g.gid >> 8) as u8, (g.gid & 0xff) as u8],
                    StringFormat::Hexadecimal,
                )],
            ));
            x += g.avance_pt;
        }
    } else {
        // Una sola operación TJ: los glifos seguidos, con el ajuste
        // de avance tras cada uno (en milésimas de em; positivo
        // acerca el glifo siguiente).
        let mut items: Vec<Object> = Vec::new();
        let n = glifos.len();
        for (i, g) in glifos.iter().enumerate() {
            items.push(Object::String(
                vec![(g.gid >> 8) as u8, (g.gid & 0xff) as u8],
                StringFormat::Hexadecimal,
            ));
            if i + 1 < n {
                let dx_sig = glifos[i + 1].despl_x_pt;
                let ajuste = (g.avance_fuente_pt - g.avance_pt - dx_sig + g.despl_x_pt)
                    * 1000.0
                    / tam;
                if ajuste.abs() >= 0.5 {
                    items.push(Object::Integer(ajuste.round() as i64));
                }
            }
        }
        // El desplazamiento horizontal del primer glifo va en el
        // cursor de texto.
        let x0 = palabra.x_mm + glifos[0].despl_x_pt;
        capa.set_text_cursor(Mm(x0), Mm(y_base_mm));
        capa.add_operation(Operation::new("TJ", vec![Object::Array(items)]));
    }
    capa.end_text_section();
}

/// Dibuja una forma: rectángulo, elipse, línea o cuadro de texto.
fn dibujar_forma(
    capa: &printpdf::PdfLayerReference,
    forma: &FormaDisenada,
    pagina: &PaginaDisenada,
    fuentes: &Fuentes,
    fp: &mut FuentesPdf,
) -> Result<(), Box<dyn Error>> {
    let alto = pagina.alto_mm;
    let x0 = forma.x_mm;
    let x1 = forma.x_mm + forma.ancho_mm;
    // En PDF el origen está abajo: superior e inferior en mm
    // desde abajo.
    let y_sup = alto - forma.y_mm;
    let y_inf = alto - forma.y_mm - forma.alto_mm;
    match forma.tipo {
        TipoForma::Rectangulo | TipoForma::CuadroTexto => {
            if forma.relleno.is_some() || forma.borde_ancho_pt > 0.0 {
                let modo = match (forma.relleno.is_some(), forma.borde_ancho_pt > 0.0)
                {
                    (true, true) => PaintMode::FillStroke,
                    (true, false) => PaintMode::Fill,
                    (false, true) => PaintMode::Stroke,
                    (false, false) => PaintMode::Fill,
                };
                if let Some(r) = &forma.relleno {
                    let (rr, gg, bb) = color_rgb(&Some(r.clone()));
                    capa.set_fill_color(Color::Rgb(Rgb::new(rr, gg, bb, None)));
                }
                if forma.borde_ancho_pt > 0.0 {
                    let (rr, gg, bb) = color_rgb(&forma.borde_color);
                    capa.set_outline_color(Color::Rgb(Rgb::new(rr, gg, bb, None)));
                    capa.set_outline_thickness(forma.borde_ancho_pt);
                }
                capa.add_rect(Rect {
                    ll: Point {
                        x: Pt(mm_a_pt(x0)),
                        y: Pt(mm_a_pt(y_inf)),
                    },
                    ur: Point {
                        x: Pt(mm_a_pt(x1)),
                        y: Pt(mm_a_pt(y_sup)),
                    },
                    mode: modo,
                    winding: WindingOrder::NonZero,
                });
            }
            if forma.tipo == TipoForma::CuadroTexto {
                dibujar_lineas(capa, &forma.lineas, pagina, fuentes, fp)?;
            }
        }
        TipoForma::Elipse => {
            dibujar_elipse(capa, forma, y_sup, y_inf);
        }
        TipoForma::Linea => {
            if forma.borde_ancho_pt > 0.0 {
                let (rr, gg, bb) = color_rgb(&forma.borde_color);
                capa.set_outline_color(Color::Rgb(Rgb::new(rr, gg, bb, None)));
                capa.set_outline_thickness(forma.borde_ancho_pt);
                // Diagonal del rectángulo de la forma, según los
                // volteos de DrawingML.
                let (xa, ya, xb, yb) = match (forma.volteo_h, forma.volteo_v) {
                    (false, false) => (x0, y_sup, x1, y_inf),
                    (true, false) => (x1, y_sup, x0, y_inf),
                    (false, true) => (x0, y_inf, x1, y_sup),
                    (true, true) => (x1, y_inf, x0, y_sup),
                };
                capa.add_line(Line {
                    points: vec![
                        (
                            Point {
                                x: Pt(mm_a_pt(xa)),
                                y: Pt(mm_a_pt(ya)),
                            },
                            false,
                        ),
                        (
                            Point {
                                x: Pt(mm_a_pt(xb)),
                                y: Pt(mm_a_pt(yb)),
                            },
                            false,
                        ),
                    ],
                    is_closed: false,
                });
            }
        }
    }
    Ok(())
}

/// Dibuja una elipse con operaciones de trazado (4 curvas de
/// Bézier), con su relleno y su borde.
fn dibujar_elipse(
    capa: &printpdf::PdfLayerReference,
    forma: &FormaDisenada,
    y_sup_mm: f32,
    y_inf_mm: f32,
) {
    let cx = mm_a_pt(forma.x_mm + forma.ancho_mm / 2.0);
    let cy = mm_a_pt((y_sup_mm + y_inf_mm) / 2.0);
    let rx = mm_a_pt(forma.ancho_mm / 2.0);
    let ry = mm_a_pt((y_sup_mm - y_inf_mm) / 2.0);
    // Constante de la elipse por Bézier.
    let k = 0.5522847498f32;
    if let Some(r) = &forma.relleno {
        let (rr, gg, bb) = color_rgb(&Some(r.clone()));
        capa.set_fill_color(Color::Rgb(Rgb::new(rr, gg, bb, None)));
    }
    if forma.borde_ancho_pt > 0.0 {
        let (rr, gg, bb) = color_rgb(&forma.borde_color);
        capa.set_outline_color(Color::Rgb(Rgb::new(rr, gg, bb, None)));
        capa.set_outline_thickness(forma.borde_ancho_pt);
    }
    let pt = |x: f32, y: f32| vec![Object::Real(x), Object::Real(y)];
    let mut ops: Vec<(f32, f32, f32, f32, f32, f32)> = Vec::new();
    // Cuatro curvas, desde (cx+rx, cy) en sentido antihorario.
    ops.push((cx + rx, cy + ry * k, cx + rx * k, cy + ry, cx, cy + ry));
    ops.push((cx - rx * k, cy + ry, cx - rx, cy + ry * k, cx - rx, cy));
    ops.push((cx - rx, cy - ry * k, cx - rx * k, cy - ry, cx, cy - ry));
    ops.push((cx + rx * k, cy - ry, cx + rx, cy - ry * k, cx + rx, cy));
    let mut m = pt(cx + rx, cy);
    capa.add_operation(Operation::new("m", m.drain(..).collect()));
    for (x1, y1, x2, y2, x3, y3) in ops {
        capa.add_operation(Operation::new(
            "c",
            vec![
                Object::Real(x1),
                Object::Real(y1),
                Object::Real(x2),
                Object::Real(y2),
                Object::Real(x3),
                Object::Real(y3),
            ],
        ));
    }
    capa.add_operation(Operation::new("h", vec![]));
    let pintura = match (forma.relleno.is_some(), forma.borde_ancho_pt > 0.0) {
        (true, true) => "B",
        (true, false) => "f",
        (false, true) => "S",
        (false, false) => return,
    };
    capa.add_operation(Operation::new(pintura, vec![]));
}

/// Dibuja una tabla: sombreado de celdas, texto y bordes.
fn dibujar_tabla(
    capa: &printpdf::PdfLayerReference,
    tabla: &TablaDisenada,
    pagina: &PaginaDisenada,
    fuentes: &Fuentes,
    fp: &mut FuentesPdf,
) -> Result<(), Box<dyn Error>> {
    let alto = pagina.alto_mm;
    for (fi, fila) in tabla.filas.iter().enumerate() {
        let y_sup_pt = mm_a_pt(alto - fila.y_mm);
        let y_inf_pt = mm_a_pt(alto - fila.y_mm - fila.alto_mm);
        // Sombreado y texto de cada celda.
        for celda in &fila.celdas {
            if let Some(sombra) = &celda.sombreado {
                let (r, g, b) = color_rgb(&Some(sombra.clone()));
                capa.set_fill_color(Color::Rgb(Rgb::new(r, g, b, None)));
                capa.add_rect(Rect {
                    ll: Point {
                        x: Pt(mm_a_pt(celda.x_mm)),
                        y: Pt(y_inf_pt),
                    },
                    ur: Point {
                        x: Pt(mm_a_pt(celda.x_mm + celda.ancho_mm)),
                        y: Pt(y_sup_pt),
                    },
                    mode: PaintMode::Fill,
                    winding: WindingOrder::NonZero,
                });
            }
            dibujar_lineas(capa, &celda.lineas, pagina, fuentes, fp)?;
        }
        // Borde superior de la primera fila del primer fragmento.
        if fi == 0 && tabla.es_primer_fragmento {
            for celda in &fila.celdas {
                let b = celda
                    .bordes
                    .superior
                    .clone()
                    .or_else(|| tabla.bordes.superior.clone());
                dibujar_borde_h(capa, &b, celda.x_mm, celda.x_mm + celda.ancho_mm, y_sup_pt);
            }
        }
        // Borde inferior de la fila: el propio de la celda, o el
        // interior, o el exterior si es la última fila del último
        // fragmento.
        let ultima = fi + 1 == tabla.filas.len();
        for celda in &fila.celdas {
            let b = celda.bordes.inferior.clone().or_else(|| {
                if ultima && tabla.es_ultimo_fragmento {
                    tabla.bordes.inferior.clone()
                } else {
                    tabla.bordes.dentro_h.clone()
                }
            });
            dibujar_borde_h(capa, &b, celda.x_mm, celda.x_mm + celda.ancho_mm, y_inf_pt);
        }
        // Bordes verticales: izquierdo, derecho e internos.
        let n = fila.celdas.len();
        for (ci, celda) in fila.celdas.iter().enumerate() {
            let b_izq = celda.bordes.izquierdo.clone().or_else(|| {
                if ci == 0 {
                    tabla.bordes.izquierdo.clone()
                } else {
                    tabla.bordes.dentro_v.clone()
                }
            });
            dibujar_borde_v(capa, &b_izq, celda.x_mm, y_sup_pt, y_inf_pt);
            let b_der = celda.bordes.derecho.clone().or_else(|| {
                if ci + 1 == n {
                    tabla.bordes.derecho.clone()
                } else {
                    tabla.bordes.dentro_v.clone()
                }
            });
            dibujar_borde_v(capa, &b_der, celda.x_mm + celda.ancho_mm, y_sup_pt, y_inf_pt);
        }
    }
    Ok(())
}

/// Dibuja un segmento de borde horizontal (si existe y es visible).
fn dibujar_borde_h(
    capa: &printpdf::PdfLayerReference,
    borde: &Option<Borde>,
    x0_mm: f32,
    x1_mm: f32,
    y_pt: f32,
) {
    let Some(b) = borde else { return };
    if b.ancho_pt <= 0.0 {
        return;
    }
    let (r, g, bcol) = color_rgb(&b.color);
    capa.set_outline_color(Color::Rgb(Rgb::new(r, g, bcol, None)));
    capa.set_outline_thickness(b.ancho_pt);
    capa.add_line(Line {
        points: vec![
            (Point {
                x: Pt(mm_a_pt(x0_mm)),
                y: Pt(y_pt),
            }, false),
            (Point {
                x: Pt(mm_a_pt(x1_mm)),
                y: Pt(y_pt),
            }, false),
        ],
        is_closed: false,
    });
}

/// Dibuja un segmento de borde vertical (si existe y es visible).
fn dibujar_borde_v(
    capa: &printpdf::PdfLayerReference,
    borde: &Option<Borde>,
    x_mm: f32,
    y_sup_pt: f32,
    y_inf_pt: f32,
) {
    let Some(b) = borde else { return };
    if b.ancho_pt <= 0.0 {
        return;
    }
    let (r, g, bcol) = color_rgb(&b.color);
    capa.set_outline_color(Color::Rgb(Rgb::new(r, g, bcol, None)));
    capa.set_outline_thickness(b.ancho_pt);
    capa.add_line(Line {
        points: vec![
            (Point {
                x: Pt(mm_a_pt(x_mm)),
                y: Pt(y_sup_pt),
            }, false),
            (Point {
                x: Pt(mm_a_pt(x_mm)),
                y: Pt(y_inf_pt),
            }, false),
        ],
        is_closed: false,
    });
}

/// Dibuja una imagen incrustada en su lugar y tamaño.
fn dibujar_imagen(
    capa: &printpdf::PdfLayerReference,
    img: &ImagenDisenada,
    pagina: &PaginaDisenada,
) -> Result<(), Box<dyn Error>> {
    let dinamica = image::load_from_memory(&img.datos)?;
    let imagen = Image::from_dynamic_image(&dinamica);
    let dpi = 96.0f32;
    let ancho_pt = mm_a_pt(img.ancho_mm);
    let alto_pt = mm_a_pt(img.alto_mm);
    let ancho_natural_pt = dinamica.width() as f32 * 72.0 / dpi;
    let alto_natural_pt = dinamica.height() as f32 * 72.0 / dpi;
    imagen.add_to_layer(
        capa.clone(),
        ImageTransform {
            translate_x: Some(Mm(img.x_mm)),
            translate_y: Some(Mm(pagina.alto_mm - img.y_mm - img.alto_mm)),
            rotate: None,
            scale_x: Some(ancho_pt / ancho_natural_pt),
            scale_y: Some(alto_pt / alto_natural_pt),
            dpi: Some(dpi),
        },
    );
    Ok(())
}

/// Color hexadecimal RRGGBB a componentes 0.0-1.0. Negro si no vale.
fn color_rgb(color: &Option<String>) -> (f32, f32, f32) {
    match color {
        Some(h) if h.len() == 6 => {
            let n = u32::from_str_radix(h, 16).unwrap_or(0);
            (
                ((n >> 16) & 0xFF) as f32 / 255.0,
                ((n >> 8) & 0xFF) as f32 / 255.0,
                (n & 0xFF) as f32 / 255.0,
            )
        }
        _ => (0.0, 0.0, 0.0),
    }
}
