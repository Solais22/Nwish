//! Sondeo v0.33: vuelca la geometría completa de una página
//! (fragmentos, imágenes, rellenos, dibujos) para medir imposiciones.
use nwish::pdf_entrada::leer_pdf;

fn main() {
    let ruta = std::env::args().nth(1).expect("falta ruta pdf");
    let pag: u32 = std::env::args().nth(2).expect("falta pagina").parse().unwrap();
    let bytes = std::fs::read(&ruta).expect("no se pudo leer el pdf");
    let pdf = leer_pdf(&bytes).expect("no se pudo extraer el pdf");
    for p in &pdf.paginas {
        if p.numero != pag {
            continue;
        }
        println!(
            "PAGINA {} ancho={} alto={} rot={} frags={} imgs={} rellenos={} dibujos={}",
            p.numero,
            p.ancho_pt,
            p.alto_pt,
            p.rotacion,
            p.fragmentos.len(),
            p.imagenes.len(),
            p.rellenos.len(),
            p.dibujos.len()
        );
        for img in &p.imagenes {
            println!(
                "  IMG x={:.1} y={:.1} {:.1}x{:.1} {}",
                img.x, img.y, img.ancho_pt, img.alto_pt, img.nombre
            );
        }
        for r in &p.rellenos {
            println!(
                "  RELLENO x0={:.1} y0={:.1} x1={:.1} y1={:.1} {:?}",
                r.x0, r.y0, r.x1, r.y1, r.color
            );
        }
        // Resumen de fragmentos: bbox del texto y huecos verticales en x
        let mut xs: Vec<(f32, f32)> = p
            .fragmentos
            .iter()
            .map(|f| (f.x, f.x + f.ancho))
            .collect();
        xs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let mut ys: Vec<(f32, f32)> = p
            .fragmentos
            .iter()
            .map(|f| (f.y, f.y + f.tamano))
            .collect();
        ys.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        println!(
            "  texto x: {:.1}..{:.1}  y: {:.1}..{:.1}",
            xs.first().map(|v| v.0).unwrap_or(0.0),
            xs.iter().map(|v| v.1).fold(0.0f32, f32::max),
            ys.first().map(|v| v.0).unwrap_or(0.0),
            ys.iter().map(|v| v.1).fold(0.0f32, f32::max)
        );
        for f in &p.fragmentos {
            if f.angulo.abs() > 1.0 || f.vertical {
                println!(
                    "  ROTADO ang={:.0} vert={} x={:.1} y={:.1} w={:.1} | {:?}",
                    f.angulo, f.vertical, f.x, f.y, f.ancho, f.texto
                );
            }
        }
    }
}
