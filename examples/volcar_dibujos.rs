//! Vuelca los dibujos vectoriales extraídos de un PDF (tras el
//! agrupamiento denso) para depurar la regla de racimos (v0.52, W2).
//! Uso: cargo run --release --example volcar_dibujos -- <pdf> [pagina]
//! Salida TSV por dibujo: pagina, x, y, ancho, alto, forma,
//! color_trazo, grosor, con_trazo, color_relleno, con_relleno,
//! n_polilineas, n_puntos, orden, grupo_multicolor(n_miembros).
//! Además, por página: nº de dibujos, agrupados y racimos.
use nwish::pdf_entrada::leer_pdf;

fn main() {
    let ruta = std::env::args().nth(1).expect("falta ruta pdf");
    let solo_pagina: Option<u32> = std::env::args().nth(2).and_then(|s| s.parse().ok());
    let bytes = std::fs::read(&ruta).expect("no se pudo leer el pdf");
    let pdf = leer_pdf(&bytes).expect("no se pudo extraer el pdf");
    println!("pag\tx\ty\tancho\talto\tforma\tct_r\tct_g\tct_b\tgrosor\tcon_trazo\tcr_r\tcr_g\tcr_b\tcon_relleno\tn_poli\tn_pts\torden\tgrupo");
    for p in &pdf.paginas {
        if let Some(n) = solo_pagina {
            if p.numero != n {
                continue;
            }
        }
        println!(
            "# PAG {} {}x{}pt dibujos={} agrupados={} racimos={} fragmentos={}",
            p.numero,
            p.ancho_pt,
            p.alto_pt,
            p.dibujos.len(),
            p.dibujos_agrupados,
            p.racimos_dibujos,
            p.fragmentos.len()
        );
        for d in &p.dibujos {
            let (cr, cg, cb) = d.color_relleno.unwrap_or((0, 0, 0));
            let n_pts: usize = d.polilineas.iter().map(|p| p.len()).sum();
            println!(
                "{}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t{:?}\t{}\t{}\t{}\t{:.2}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                p.numero,
                d.x,
                d.y,
                d.ancho_pt,
                d.alto_pt,
                d.forma,
                d.color_trazo.0,
                d.color_trazo.1,
                d.color_trazo.2,
                d.grosor_pt,
                d.con_trazo,
                cr,
                cg,
                cb,
                d.con_relleno,
                d.polilineas.len(),
                n_pts,
                d.orden,
                d.grupo_multicolor
                    .as_ref()
                    .map(|m| m.len().to_string())
                    .unwrap_or_default(),
            );
        }
        // Fragmentos de texto (centros) para medir «texto dentro» del
        // racimo: F, pagina, cx, cy, texto.
        for f in &p.fragmentos {
            if f.texto.trim().is_empty() {
                continue;
            }
            println!(
                "F\t{}\t{:.1}\t{:.1}\t{}",
                p.numero,
                f.x + f.ancho / 2.0,
                f.y - f.tamano / 2.0,
                f.texto.replace('\t', " ").replace('\n', " "),
            );
        }
    }
}
