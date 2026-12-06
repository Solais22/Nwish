//! Sonda v0.39: vuelca fragmentos, dibujos y rellenos de una página
//! en coordenadas del motor, para diagnosticar la p150 (caja
//! "Investigación") y las bandas 74/85.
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
            p.numero, p.ancho_pt, p.alto_pt, p.rotacion,
            p.fragmentos.len(), p.imagenes.len(), p.rellenos.len(), p.dibujos.len()
        );
        for d in &p.dibujos {
            println!(
                "  DIBUJO forma={:?} trazo={} x={:.1} y={:.1} {:.1}x{:.1} color={:?} relleno={:?}",
                d.forma, d.con_trazo, d.x, d.y, d.ancho_pt, d.alto_pt, d.color_trazo, d.color_relleno
            );
        }
        for r in &p.rellenos {
            println!(
                "  RELLENO x0={:.1} y0={:.1} x1={:.1} y1={:.1} {:?}",
                r.x0, r.y0, r.x1, r.y1, r.color
            );
        }
        let mut frags: Vec<_> = p.fragmentos.iter().collect();
        frags.sort_by(|a, b| {
            a.y.partial_cmp(&b.y).unwrap().then(a.x.partial_cmp(&b.x).unwrap())
        });
        for f in frags {
            println!(
                "  FRAG y={:6.1} x={:6.1}..{:6.1} tam={:4.1} | {}",
                f.y, f.x, f.x + f.ancho, f.tamano,
                f.texto.chars().take(60).collect::<String>()
            );
        }
    }
}
