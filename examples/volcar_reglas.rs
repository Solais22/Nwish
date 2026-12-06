// Ejemplo temporal: vuelca reglas verticales con su rango y y rellenos de una página.
use nwish::pdf_entrada::{leer_pdf, ReglaVertical};
fn main() {
    let ruta = std::env::args().nth(1).unwrap();
    let pag = std::env::args().nth(2).unwrap().parse::<usize>().unwrap();
    let bytes = std::fs::read(&ruta).unwrap();
    let pdf = leer_pdf(&bytes).unwrap();
    let p = &pdf.paginas[pag - 1];
    println!("página {}: {}x{} pt", p.numero, p.ancho_pt, p.alto_pt);
    let mut vs: Vec<&ReglaVertical> = p.reglas_verticales.iter().collect();
    vs.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap().then(a.y0.partial_cmp(&b.y0).unwrap()));
    for r in vs {
        println!("  V x={:8.2} y0={:7.2} y1={:7.2}", r.x, r.y0, r.y1);
    }
    println!("  rellenos:");
    for r in &p.rellenos {
        println!("  R x0={:8.2} x1={:8.2} y0={:7.2} y1={:7.2} #{:02X}{:02X}{:02X}", r.x0, r.x1, r.y0, r.y1, r.color.0, r.color.1, r.color.2);
    }
}
