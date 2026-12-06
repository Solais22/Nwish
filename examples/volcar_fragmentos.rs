//! Vuelca los fragmentos extraídos de un PDF (texto, x, y, tamaño,
//! color, enlace, ángulo) para depurar la reconstrucción.
//! Uso: cargo run --example volcar_fragmentos -- <pdf> [pagina]
use nwish::pdf_entrada::leer_pdf;

fn main() {
    let ruta = std::env::args().nth(1).expect("falta ruta pdf");
    let solo_pagina: Option<u32> = std::env::args().nth(2).and_then(|s| s.parse().ok());
    let bytes = std::fs::read(&ruta).expect("no se pudo leer el pdf");
    let pdf = leer_pdf(&bytes).expect("no se pudo extraer el pdf");
    for p in &pdf.paginas {
        if let Some(n) = solo_pagina {
            if p.numero != n {
                continue;
            }
        }
        println!(
            "=== PÁGINA {} ({}x{} pt) imagen={} rotado={} fallidas={:?}",
            p.numero, p.ancho_pt, p.alto_pt, p.tiene_imagen, p.texto_rotado, p.imagenes_fallidas
        );
        for img in &p.imagenes {
            println!(
                "  IMG {} x={:.1} y={:.1} {:.0}x{:.0}pt {:?} {} bytes",
                img.nombre,
                img.x,
                img.y,
                img.ancho_pt,
                img.alto_pt,
                img.formato,
                img.datos.len()
            );
        }
        let mut reglas = p.reglas_horizontales.clone();
        reglas.sort_by(|a, b| {
            a.y.partial_cmp(&b.y)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.x0.partial_cmp(&b.x0).unwrap_or(std::cmp::Ordering::Equal))
        });
        let mut ys: Vec<f32> = Vec::new();
        for r in &reglas {
            if ys.last().map(|p| (r.y - *p).abs() > 1.0).unwrap_or(true) {
                ys.push(r.y);
            }
        }
        println!("  REGLAS: {} segmentos, {} y distintas: {:?}", reglas.len(), ys.len(), ys);
        let mut frags = p.fragmentos.clone();
        frags.sort_by(|a, b| {
            a.y.partial_cmp(&b.y)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
        });
        for f in &frags {
            println!(
                "  y={:7.1} x={:7.1} tam={:4.1} ang={:5.1} neg={} cur={} color={:?} enl={} nota={:?} | {:?}",
                f.y,
                f.x,
                f.tamano,
                f.angulo,
                f.negrita,
                f.cursiva,
                f.color,
                f.enlace.as_deref().unwrap_or("-"),
                f.nota_pie,
                f.texto
            );
        }
    }
}
