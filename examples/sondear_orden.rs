//! Sondeo v0.33: vuelca los fragmentos de una página en orden de
//! extracción con su orden de estructura, para diagnosticar el orden
//! de lectura de las diapositivas 11 y 19 de evolución.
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
        println!("=== PAGINA {} ({}x{} pt)", p.numero, p.ancho_pt, p.alto_pt);
        for (i, f) in p.fragmentos.iter().enumerate() {
            println!(
                "  [{:2}] mcid={:?} ord_est={:?} rol={:?} y={:7.1} x={:7.1} tam={:4.1} neg={} | {:?}",
                i, f.mcid, f.orden_estructura, f.rol_estructura, f.y, f.x, f.tamano, f.negrita, f.texto
            );
        }
    }
}
