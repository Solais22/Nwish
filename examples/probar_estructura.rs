//! Prueba de la lectura del árbol de estructura (v0.14): vuelca por
//! página si el PDF está etiquetado, su idioma, y los primeros
//! fragmentos con su MCID, orden de estructura y rol.
//! Uso: probar_estructura <archivo.pdf>

use nwish::pdf_entrada::leer_pdf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 {
        eprintln!("Uso: probar_estructura <archivo.pdf>");
        std::process::exit(1);
    }
    let bytes = std::fs::read(&args[1]).expect("no se pudo leer el archivo");
    let pdf = leer_pdf(&bytes).expect("no se pudo leer el PDF");
    println!(
        "etiquetado={} elementos_estructura={} idioma={:?} imagenes_con_descripcion={}",
        pdf.etiquetado,
        pdf.elementos_estructura,
        pdf.idioma,
        pdf.imagenes_con_descripcion
    );
    for pagina in &pdf.paginas {
        let con_orden = pagina
            .fragmentos
            .iter()
            .filter(|f| f.orden_estructura.is_some())
            .count();
        println!(
            "pagina {}: {} fragmentos, {} con orden de estructura, {} imagenes",
            pagina.numero,
            pagina.fragmentos.len(),
            con_orden,
            pagina.imagenes.len()
        );
        for frag in pagina.fragmentos.iter().take(8) {
            println!(
                "  mcid={:?} orden={:?} rol={:?} | {}",
                frag.mcid,
                frag.orden_estructura,
                frag.rol_estructura,
                frag.texto.chars().take(60).collect::<String>()
            );
        }
        for img in &pagina.imagenes {
            println!(
                "  imagen mcid={:?} descripcion={:?} {}x{} pt",
                img.mcid, img.descripcion, img.ancho_pt, img.alto_pt
            );
        }
    }
}
