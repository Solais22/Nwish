//! Vuelca los dicts de fuente de un PDF (temporal, para depurar Type3).
use lopdf::{Document, Object};

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    let path = std::env::args().nth(1).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let doc = Document::load_mem(&bytes).unwrap();
    for (id, obj) in doc.objects.iter() {
        let dict = match obj.as_dict() { Ok(d) => d, Err(_) => continue };
        let sub = dict.get(b"Subtype").ok().and_then(|v| v.as_name().ok())
            .map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
        if sub == "Type3" || sub == "Type0" {
            println!("=== fuente {:?} Subtype={} ===", id, sub);
            for (k, v) in dict.iter() {
                let ks = String::from_utf8_lossy(k).into_owned();
                if ks == "CharProcs" || ks == "FontMatrix" || ks == "FontBBox" || ks == "Encoding" || ks == "ToUnicode" || ks == "BaseFont" || ks == "FirstChar" || ks == "LastChar" || ks == "Widths" || ks == "Resources" {
                    println!("  {} = {:?}", ks, v);
                    if ks == "CharProcs" {
                        if let Ok(d2) = doc.get_object(match v { Object::Reference(r) => *r, _ => continue }).and_then(|o| o.as_dict()) {
                            for (g, go) in d2.iter() {
                                println!("    glifo {} -> {:?}", String::from_utf8_lossy(g), go);
                            }
                        }
                    }
                    if ks == "ToUnicode" {
                        if let Object::Reference(r) = v {
                            if let Ok(o) = doc.get_object(*r) {
                                if let Ok(s) = o.as_stream() {
                                    let c = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
                                    println!("    ToUnicode ({} bytes): {}", c.len(), String::from_utf8_lossy(&c));
                                }
                            }
                        }
                    }
                    if ks == "Resources" {
                        println!("    Resources: {:?}", v);
                    }
                }
            }
        }
    }
}
