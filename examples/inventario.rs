//! Inventario de rasgos del Paquete D en los corpus (temporal).
use lopdf::{Document, Object};
use std::collections::HashSet;

fn walk(obj: &Object, doc: &Document, depth: u32, hits: &mut HashSet<&'static str>) {
    if depth > 5 { return; }
    match obj {
        Object::Dictionary(d) => {
            for (k, v) in d.iter() {
                let ks = String::from_utf8_lossy(k).into_owned();
                if ks == "Subtype" {
                    if let Ok(n) = v.as_name() {
                        if String::from_utf8_lossy(n).into_owned() == "Type3" { hits.insert("Type3"); }
                    }
                }
                if ks == "WMode" { hits.insert("WMode"); }
                if ks == "ShadingType" {
                    if let Ok(n) = v.as_i64() {
                        if (4..=7).contains(&n) { hits.insert("Gouraud4-7"); }
                        if n == 2 || n == 3 { hits.insert("Shading2-3"); }
                    }
                }
                if ks == "PatternType" {
                    if let Ok(n) = v.as_i64() {
                        if n == 1 { hits.insert("TilingPattern"); }
                        if n == 2 { hits.insert("ShadingPattern"); }
                    }
                }
                if ks == "ColorSpace" {
                    let txt = format!("{:?}", v);
                    if txt.contains("Lab") { hits.insert("Lab"); }
                    if txt.contains("Separation") { hits.insert("Separation"); }
                    if txt.contains("DeviceN") { hits.insert("DeviceN"); }
                }
                if ks == "ExtGState" { hits.insert("ExtGState"); }
                if ks == "SMask" { hits.insert("SMask"); }
                if ks == "Metadata" { hits.insert("XMP"); }
                walk(v, doc, depth + 1, hits);
            }
        }
        Object::Array(a) => { for v in a { walk(v, doc, depth + 1, hits); } }
        Object::Stream(s) => { walk(&Object::Dictionary(s.dict.clone()), doc, depth + 1, hits); }
        Object::Reference(id) => {
            if depth < 2 {
                if let Ok(o) = doc.get_object(*id) { walk(o, doc, depth + 1, hits); }
            }
        }
        _ => {}
    }
}

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    let args: Vec<String> = std::env::args().collect();
    let mut files: Vec<String> = Vec::new();
    for dir in &args[1..] {
        for e in walkdir(dir) { files.push(e); }
    }
    files.sort();
    let mut total = 0;
    let mut counts: std::collections::HashMap<&'static str, usize> = Default::default();
    for f in &files {
        let f2 = f.clone();
        let res = std::panic::catch_unwind(move || {
            let bytes = match std::fs::read(&f2) { Ok(b) => b, Err(_) => return None };
            let doc = match Document::load_mem(&bytes) { Ok(d) => d, Err(_) => return None };
            let mut hits: HashSet<&'static str> = HashSet::new();
            for (_, o) in doc.objects.iter() {
                walk(o, &doc, 0, &mut hits);
            }
            Some((f2, hits))
        });
        let (f, hits) = match res { Ok(Some(x)) => x, _ => continue };
        total += 1;
        for h in &hits { *counts.entry(h).or_insert(0) += 1; }
        if !hits.is_empty() && hits.iter().any(|h| !matches!(*h, "XMP" | "ExtGState" | "SMask" | "Shading2-3")) {
            println!("{}: {}", f, hits.iter().cloned().collect::<Vec<_>>().join(","));
        }
    }
    eprintln!("total cargados: {}", total);
    let mut cs: Vec<_> = counts.into_iter().collect();
    cs.sort_by(|a, b| b.1.cmp(&a.1));
    for (k, v) in cs { eprintln!("{}: {}", k, v); }
}

fn walkdir(dir: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_string()];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() { stack.push(p.to_string_lossy().into_owned()); }
                else if p.extension().map(|x| x == "pdf").unwrap_or(false) {
                    out.push(p.to_string_lossy().into_owned());
                }
            }
        }
    }
    out
}
