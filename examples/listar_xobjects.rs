//! Lista los XObjects de una página con su nombre, subtipo, BBox y
//! tamaño del stream, para identificar qué XObject es cada mockup
//! (v0.52, W2). Uso: cargo run --release --example listar_xobjects
//! -- <pdf> [pagina]
use lopdf::{Document, Object};

fn dict_get<'a>(doc: &'a Document, obj: &'a Object, key: &[u8]) -> Option<&'a Object> {
    let d = obj.as_dict().ok()?;
    let v = d.get(key).ok()?;
    match v {
        Object::Reference(oid) => doc.get_object(*oid).ok(),
        other => Some(other),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let ruta = &args[1];
    let pagina = args.get(2).and_then(|s| s.parse::<usize>().ok()).unwrap_or(1);
    let doc = Document::load(ruta).expect("no se pudo abrir el PDF");
    let paginas = doc.get_pages();
    let (_num, id) = paginas.iter().nth(pagina - 1).expect("página fuera de rango");
    let page = doc.get_object(*id).expect("sin página").clone();
    let recursos = dict_get(&doc, &page, b"Resources").expect("sin recursos");
    let xobjects = dict_get(&doc, recursos, b"XObject").expect("sin XObject");
    let xd = xobjects.as_dict().expect("XObject no es dict");
    for (nombre, obj) in xd.iter() {
        let Object::Reference(oid) = obj else { continue };
        let Ok(stream) = doc.get_object(*oid).and_then(|o| o.as_stream()) else {
            continue;
        };
        let dict = &stream.dict;
        let bbox: Vec<String> = dict
            .get(b"BBox")
            .ok()
            .and_then(|v| v.as_array().ok())
            .map(|a| {
                a.iter()
                    .map(|x| format!("{x:?}"))
                    .collect::<Vec<String>>()
            })
            .unwrap_or_default();
        let subtipo = dict
            .get(b"Subtype")
            .ok()
            .and_then(|v| v.as_name().ok())
            .map(|n| String::from_utf8_lossy(n).into_owned())
            .unwrap_or_else(|| "?".to_string());
        println!(
            "{} subtype={} bbox=[{}] bytes={}",
            String::from_utf8_lossy(nombre),
            subtipo,
            bbox.join(" "),
            stream.content.len()
        );
    }
}
