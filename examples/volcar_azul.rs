// Diagnóstico temporal v0.20: vuelca degradados y rellenos azules por página.
use nwish::pdf_entrada::leer_pdf;
fn main() {
    let ruta = std::env::args().nth(1).unwrap();
    let bytes = std::fs::read(&ruta).unwrap();
    let pdf = leer_pdf(&bytes).unwrap();
    let mut tot_deg = 0usize;
    let mut tot_rel_azul = 0usize;
    let mut pags_con_deg = 0usize;
    for p in &pdf.paginas {
        let mut lineas: Vec<String> = Vec::new();
        for d in &p.degradados {
            tot_deg += 1;
            lineas.push(format!(
                "  DEG x0={:7.2} x1={:7.2} y0={:7.2} y1={:7.2} #{:02X}{:02X}{:02X}",
                d.x0, d.x1, d.y0, d.y1, d.color.0, d.color.1, d.color.2
            ));
        }
        for r in &p.rellenos {
            if r.color == (0, 72, 224) {
                tot_rel_azul += 1;
                lineas.push(format!(
                    "  REL-AZUL x0={:7.2} x1={:7.2} y0={:7.2} y1={:7.2}",
                    r.x0, r.x1, r.y0, r.y1
                ));
            }
        }
        if !p.degradados.is_empty() {
            pags_con_deg += 1;
        }
        if !lineas.is_empty() {
            println!("página {} ({}x{} pt):", p.numero, p.ancho_pt, p.alto_pt);
            for l in lineas {
                println!("{l}");
            }
        }
    }
    println!(
        "TOTAL: {} degradados en {} páginas; {} rellenos 0048E0",
        tot_deg, pags_con_deg, tot_rel_azul
    );
}
