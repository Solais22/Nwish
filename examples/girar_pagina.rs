//! Gira una página de un PDF (pone /Rotate) sin tocar el contenido:
//! sirve para probar el orden de lectura en páginas giradas.
//! Uso: girar_pagina <entrada.pdf> <nº página 1..> <grados> <salida.pdf>

use lopdf::{Document, Object};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 5 {
        eprintln!("Uso: girar_pagina <entrada.pdf> <pagina> <grados> <salida.pdf>");
        std::process::exit(1);
    }
    let mut doc = Document::load(&args[1]).expect("no se pudo leer el PDF");
    let n: u32 = args[2].parse().expect("nº de página");
    let grados: i64 = args[3].parse().expect("grados");
    let paginas = doc.get_pages();
    let id = paginas.get(&n).copied().expect("la página no existe");
    let dict = doc
        .get_dictionary_mut(id)
        .expect("la página no tiene diccionario");
    dict.set("Rotate", Object::Integer(grados));
    doc.save(&args[4]).expect("no se pudo guardar el PDF");
    println!("Página {} girada {} grados -> {}", n, grados, args[4]);
}
