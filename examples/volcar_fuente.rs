//! Prueba de viabilidad: extrae los programas de fuente (FontFile2)
//! del PDF y comprueba si son TTF válidos y qué caracteres cubre su cmap.
//! Solo para diagnóstico, no forma parte del motor.

use lopdf::{Document, Object};
use std::collections::HashSet;

fn main() {
    let ruta = std::env::args().nth(1).expect("ruta al PDF");
    let bytes = std::fs::read(&ruta).expect("leer PDF");
    let doc = Document::load_mem(&bytes).expect("cargar PDF");
    // Caracteres que usa el documento (muestra representativa).
    let muestra: HashSet<char> = " \n\x0C #(),-./0123456789:=?ACDEFGHIJKLMNOPQRSTUVWZabcdefghijlmnopqrstuvwxyz·¿áéíñó–“”".chars().collect();
    for (id, obj) in doc.objects.iter() {
        let dict = match obj.as_dict() {
            Ok(d) => d,
            Err(_) => continue,
        };
        let tipo = dict
            .get(b"Type")
            .ok()
            .and_then(|o| o.as_name().ok())
            .map(|n| String::from_utf8_lossy(n).into_owned())
            .unwrap_or_default();
        if tipo != "FontDescriptor" {
            continue;
        }
        let nombre = dict
            .get(b"FontName")
            .ok()
            .and_then(|o| o.as_name().ok())
            .map(|n| String::from_utf8_lossy(n).into_owned())
            .unwrap_or_default();
        println!("--- FontDescriptor {} (id {:?})", nombre, id);
        for clave in [b"FontFile2".as_slice(), b"FontFile".as_slice(), b"FontFile3".as_slice()] {
            if let Ok(obj_ff) = dict.get(clave) {
                let res = match obj_ff {
                    Object::Reference(rid) => doc.get_object(*rid),
                    o => Ok(o),
                };
                if let Ok(o) = res {
                    if let Ok(stream) = o.as_stream() {
                        match stream.decompressed_content() {
                            Ok(datos) => {
                                let magia = if datos.len() >= 4 {
                                    format!("{:02X} {:02X} {:02X} {:02X}", datos[0], datos[1], datos[2], datos[3])
                                } else {
                                    "corto".to_string()
                                };
                                println!(
                                    "  {:?}: {} bytes, magia: {}",
                                    String::from_utf8_lossy(clave),
                                    datos.len(),
                                    magia
                                );
                                match ttf_parser::Face::parse(&datos, 0) {
                                    Ok(cara) => {
                                        println!(
                                            "    TTF válido: {} glifos, unidades/em: {}",
                                            cara.number_of_glyphs(),
                                            cara.units_per_em()
                                        );
                                        let mut sin_cmap = 0usize;
                                        let mut con_cmap = 0usize;
                                        for c in &muestra {
                                            match cara.glyph_index(*c) {
                                                Some(_) => con_cmap += 1,
                                                None => sin_cmap += 1,
                                            }
                                        }
                                        let faltan: String = muestra
                                            .iter()
                                            .filter(|c| cara.glyph_index(**c).is_none())
                                            .collect();
                                        println!(
                                            "    cmap: {} de {} caracteres del documento mapeados, {} sin mapear: {:?}",
                                            con_cmap,
                                            muestra.len(),
                                            sin_cmap,
                                            faltan
                                        );
                                    }
                                    Err(e) => println!("    TTF NO válido: {:?}", e),
                                }
                            }
                            Err(e) => println!("  {:?}: no se pudo descomprimir: {:?}", String::from_utf8_lossy(clave), e),
                        }
                    }
                }
            }
        }
    }
}
