//! Vuelca el árbol de estructura de un PDF etiquetado (StructTreeRoot,
//! roles, /Alt, /Lang, /ParentTree) y las marcas de contenido de cada
//! página. Solo para depurar el Paquete B.
//! Uso: cargo run --example volcar_estructura -- <pdf>
use lopdf::{Document, Object};

fn texto(obj: &Object) -> String {
    match obj {
        Object::Name(n) => String::from_utf8_lossy(n).into_owned(),
        Object::String(s, _) => String::from_utf8_lossy(s).into_owned(),
        Object::Integer(i) => i.to_string(),
        Object::Real(r) => r.to_string(),
        Object::Reference(id) => format!("ref {} {} R", id.0, id.1),
        Object::Array(a) => {
            let partes: Vec<String> = a.iter().map(texto).collect();
            format!("[{}]", partes.join(" "))
        }
        Object::Dictionary(d) => {
            let mut partes = Vec::new();
            for (k, v) in d.iter() {
                partes.push(format!(
                    "/{}={}",
                    String::from_utf8_lossy(k),
                    texto(v)
                ));
            }
            format!("<<{}>>", partes.join(" "))
        }
        Object::Stream(s) => format!("stream({} claves)", s.dict.len()),
        Object::Boolean(b) => b.to_string(),
        Object::Null => "null".into(),
    }
}

fn resolver<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a Object> {
    match obj {
        Object::Reference(id) => doc.get_object(*id).ok(),
        other => Some(other),
    }
}

fn dict_get<'a>(doc: &'a Document, obj: &'a Object, clave: &[u8]) -> Option<&'a Object> {
    let res = resolver(doc, obj)?;
    let d = res.as_dict().ok()?;
    d.get(clave).ok()
}

fn caminar(doc: &Document, elem: &Object, prof: usize, max_prof: usize) {
    if prof > max_prof {
        println!("{}... (demasiado profundo)", "  ".repeat(prof));
        return;
    }
    let Some(d) = resolver(doc, elem).and_then(|o| o.as_dict().ok()) else {
        println!("{}K = {}", "  ".repeat(prof), texto(elem));
        return;
    };
    let rol = d
        .get(b"S")
        .ok()
        .map(|o| texto(o))
        .unwrap_or_else(|| "?".into());
    let tipo = d
        .get(b"Type")
        .ok()
        .map(|o| texto(o))
        .unwrap_or_default();
    let mut extra = String::new();
    if let Ok(alt) = d.get(b"Alt") {
        extra.push_str(&format!(" Alt={:?}", texto(alt)));
    }
    if let Ok(lang) = d.get(b"Lang") {
        extra.push_str(&format!(" Lang={:?}", texto(lang)));
    }
    if let Ok(t) = d.get(b"T") {
        extra.push_str(&format!(" T={:?}", texto(t)));
    }
    if let Ok(pg) = d.get(b"Pg") {
        extra.push_str(&format!(" Pg={}", texto(pg)));
    }
    println!(
        "{}{} {} {}{}",
        "  ".repeat(prof),
        tipo,
        rol,
        texto(elem),
        extra
    );
    if let Ok(k) = d.get(b"K") {
        let k_res = resolver(doc, k).unwrap_or(k);
        match k_res {
            Object::Array(arr) => {
                for hijo in arr {
                    caminar(doc, hijo, prof + 1, max_prof);
                }
            }
            Object::Integer(_) => {
                println!("{}MCID {}", "  ".repeat(prof + 1), texto(k_res));
            }
            Object::Dictionary(_) => {
                // MCR: /Type /MCR /Pg ... /MCID ...
                let mcr_pg = dict_get(doc, k_res, b"Pg").map(|o| texto(o));
                let mcr_mcid = dict_get(doc, k_res, b"MCID").map(|o| texto(o));
                let mcr_tipo = dict_get(doc, k_res, b"Type").map(|o| texto(o));
                println!(
                    "{}MCR tipo={:?} Pg={:?} MCID={:?}",
                    "  ".repeat(prof + 1),
                    mcr_tipo,
                    mcr_pg,
                    mcr_mcid
                );
            }
            _ => println!("{}K = {}", "  ".repeat(prof + 1), texto(k_res)),
        }
    }
}

fn main() {
    let ruta = std::env::args().nth(1).expect("falta ruta pdf");
    let bytes = std::fs::read(&ruta).expect("no se pudo leer el pdf");
    let doc = Document::load_mem(&bytes).expect("no se pudo cargar el pdf");
    let catalogo = doc.catalog().expect("sin catalogo");
    println!("== CATALOGO ==");
    if let Ok(lang) = catalogo.get(b"Lang") {
        println!("Lang: {}", texto(lang));
    } else {
        println!("Lang: (no trae)");
    }
    if let Ok(mi) = catalogo.get(b"MarkInfo") {
        println!("MarkInfo: {}", texto(mi));
    } else {
        println!("MarkInfo: (no trae)");
    }
    let Some(raiz) = catalogo.get(b"StructTreeRoot").ok().cloned() else {
        println!("StructTreeRoot: (no trae) -> PDF SIN ETIQUETAR");
        return;
    };
    println!("StructTreeRoot: {}", texto(&raiz));
    if let Some(rm) = dict_get(&doc, &raiz, b"RoleMap") {
        println!("RoleMap: {}", texto(rm));
    }
    if let Some(pt) = dict_get(&doc, &raiz, b"ParentTree") {
        // Number tree: /Nums [key obj key obj ...]
        if let Some(nums) = dict_get(&doc, pt, b"Nums") {
            if let Some(arr) = resolver(&doc, nums).and_then(|o| o.as_array().ok()) {
                println!("ParentTree: {} entradas ({} pares)", arr.len(), arr.len() / 2);
                for par in arr.chunks(2) {
                    if par.len() == 2 {
                        println!("  MCID {} -> {}", texto(&par[0]), texto(&par[1]));
                    }
                }
            }
        } else {
            println!("ParentTree: {}", texto(pt));
        }
    }
    println!("== ARBOL (K de la raiz) ==");
    if let Some(k) = dict_get(&doc, &raiz, b"K") {
        let k_res = resolver(&doc, k).unwrap_or(k);
        match k_res {
            Object::Array(arr) => {
                for hijo in arr {
                    caminar(&doc, hijo, 0, 6);
                }
            }
            _ => caminar(&doc, k, 0, 6),
        }
    }
    println!("== PAGINAS ==");
    for (num, id) in doc.get_pages() {
        let d = doc.get_dictionary(id).unwrap();
        let sp = d.get(b"StructParents").ok().map(|o| texto(o));
        let lang = d.get(b"Lang").ok().map(|o| texto(o));
        // Recursos /Properties (nombres de diccionarios de propiedades)
        let props = d
            .get(b"Resources")
            .ok()
            .and_then(|r| resolver(&doc, r))
            .and_then(|r| r.as_dict().ok())
            .and_then(|rd| rd.get(b"Properties").ok())
            .map(|p| texto(p));
        println!(
            "pag {}: StructParents={:?} Lang={:?} Properties={:?}",
            num, sp, lang, props
        );
    }
}
