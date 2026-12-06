//! Vuelca Encoding de la Type3 y el contenido de la primera página.
use lopdf::{Document, Object};

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    let path = std::env::args().nth(1).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let doc = Document::load_mem(&bytes).unwrap();
    for (_id, obj) in doc.objects.iter() {
        let dict = match obj.as_dict() { Ok(d) => d, Err(_) => continue };
        let sub = dict.get(b"Subtype").ok().and_then(|v| v.as_name().ok())
            .map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
        if sub == "Type3" {
            if let Ok(enc) = dict.get(b"Encoding") {
                println!("Encoding = {:?}", enc);
                if let Object::Reference(r) = enc {
                    if let Ok(o) = doc.get_object(*r) {
                        println!("  resuelto = {:?}", o);
                    }
                }
            }
        }
    }
    // contenido de la primera página
    let pages = doc.get_pages();
    let mut ids: Vec<_> = pages.into_iter().collect();
    ids.sort();
    if let Some((_, pid)) = ids.first() {
        match doc.get_page_content(*pid) {
            Ok(c) => println!("contenido pag1 ({} bytes): {:?}", c.len(), String::from_utf8_lossy(&c)),
            Err(e) => println!("contenido pag1 ERROR: {}", e),
        }
    }
}
