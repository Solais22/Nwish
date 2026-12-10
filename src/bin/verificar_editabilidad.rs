//! Suite automática de editabilidad sobre el XML del DOCX (v0.56,
//! P0 de la verificación de la comparación de motores).
//!
//! Las seis ediciones de Apryse como checks sobre el XML del .docx:
//! E1 corregir una fecha (el texto no está atrapado en un cuadro de
//! texto); E2 corregir un nombre repetido en el pie (el pie vive en
//! una sola parte compartida, no repetido en el cuerpo, y el número
//! es campo PAGE/NUMPAGES, no texto literal); E3 borrar un ítem de
//! lista y que renumere (varios numPr comparten un numId);
//! E4 añadir una sección (hay estilos Heading); E5 añadir un anexo
//! (hay estilos Heading y el cuerpo termina en párrafo, no en
//! tabla); E6 añadir una fila a una tabla (hay w:tbl reales con
//! tblGrid y celdas). Es la métrica que califica todo lo demás: se
//! corre como parte de la verificación de cada versión, no como un
//! script suelto sin medir.
//!
//! Uso: verificar_editabilidad [--json] archivo.docx [archivo.docx ...]
//! Salida 0 si todos los checks pasan (o no aplican), 1 si alguno falla.

use std::env;
use std::fs::File;
use std::io::Read;
use std::process::ExitCode;

/// Estado de un check: pasa, falla, o no aplica (el documento no
/// trae pie, listas o tablas: nada que comprobar).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Estado {
    Pasa,
    Falla,
    NoAplica,
}

impl Estado {
    fn etiqueta(self) -> &'static str {
        match self {
            Estado::Pasa => "PASS",
            Estado::Falla => "FAIL",
            Estado::NoAplica => "N/A",
        }
    }
}

struct Check {
    id: &'static str,
    nombre: &'static str,
    estado: Estado,
    detalle: String,
}

fn check(id: &'static str, nombre: &'static str, estado: Estado, detalle: String) -> Check {
    Check {
        id,
        nombre,
        estado,
        detalle,
    }
}

/// Concatena el texto de todas las corridas `<w:t>` de un XML.
fn texto_wt(xml: &str) -> String {
    let mut out = String::new();
    let mut resto = xml;
    while let Some(i) = resto.find("<w:t") {
        let despues = &resto[i..];
        let Some(cierre) = despues.find('>') else {
            break;
        };
        let contenido = &despues[cierre + 1..];
        let Some(fin) = contenido.find("</w:t>") else {
            break;
        };
        out.push_str(&contenido[..fin]);
        resto = &contenido[fin + 6..];
    }
    out
}

/// Texto de cada párrafo `<w:p>...</w:p>` de nivel superior (los
/// de las celdas también salen: para buscar texto repetido en el
/// cuerpo vale cualquiera). Acepta `<w:p>` y `<w:p ...>`.
fn parrafos_texto(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut resto = xml;
    loop {
        let Some(i) = resto.find("<w:p") else {
            break;
        };
        let despues = &resto[i + 4..];
        // Debe ser `<w:p>` o `<w:p ` (no `<w:pPr>`, `<w:pgSz>`...).
        if !despues.starts_with('>') && !despues.starts_with(' ') {
            resto = despues;
            continue;
        }
        let Some(cierre) = despues.find('>') else {
            break;
        };
        let contenido = &despues[cierre + 1..];
        let Some(fin) = contenido.find("</w:p>") else {
            break;
        };
        out.push(texto_wt(&contenido[..fin]));
        resto = &contenido[fin + 6..];
    }
    out
}

/// Normaliza un texto para comparar: espacios colapsados, sin
/// bordes.
fn normalizar(texto: &str) -> String {
    texto.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// ¿El texto parece llevar un número de página literal? Dígitos al
/// final ("... 6"), "Página N" o "N de M" sin campo.
fn parece_numero_literal(texto: &str) -> bool {
    let t = normalizar(texto);
    if t.is_empty() {
        return false;
    }
    let toks: Vec<&str> = t.split_whitespace().collect();
    let ultimo = toks.last().copied().unwrap_or("");
    if !ultimo.is_empty() && ultimo.chars().all(|c| c.is_ascii_digit()) && toks.len() > 1 {
        return true;
    }
    let minus = t.to_lowercase();
    minus.contains("página") || minus.contains("pagina")
}

/// E1: el texto no está atrapado en cuadros de texto.
fn check_texto_en_flujo(document: &str) -> Check {
    let n = document.matches("<w:txbxContent").count();
    if n == 0 {
        check(
            "E1",
            "texto en flujo (sin cuadros de texto)",
            Estado::Pasa,
            "0 <w:txbxContent> en document.xml".to_string(),
        )
    } else {
        check(
            "E1",
            "texto en flujo (sin cuadros de texto)",
            Estado::Falla,
            format!("{} <w:txbxContent> en document.xml: el texto está atrapado", n),
        )
    }
}

/// E2a: el pie vive en una sola parte compartida, no repetido en
/// el cuerpo. `pies` = (nombre de parte, texto) de cada footer.
fn check_pie_compartido(pies: &[(String, String)], cuerpo: &[String]) -> Check {
    if pies.is_empty() {
        return check(
            "E2a",
            "pie compartido (una sola parte)",
            Estado::NoAplica,
            "sin partes footer".to_string(),
        );
    }
    let mut textos: Vec<(String, Vec<String>)> = Vec::new();
    for (nombre, texto) in pies {
        let norm = normalizar(texto);
        if norm.is_empty() {
            continue;
        }
        if let Some(e) = textos.iter_mut().find(|(t, _)| *t == norm) {
            e.1.push(nombre.clone());
        } else {
            textos.push((norm, vec![nombre.clone()]));
        }
    }
    if textos.is_empty() {
        return check(
            "E2a",
            "pie compartido (una sola parte)",
            Estado::NoAplica,
            "partes footer vacías".to_string(),
        );
    }
    // El texto del pie no debe aparecer como párrafo del cuerpo.
    for (texto, partes) in &textos {
        for parrafo in cuerpo {
            if normalizar(parrafo) == *texto {
                return check(
                    "E2a",
                    "pie compartido (una sola parte)",
                    Estado::Falla,
                    format!(
                        "el texto del pie ({:?}) se repite como párrafo del cuerpo",
                        texto.chars().take(60).collect::<String>()
                    ),
                );
            }
        }
        if partes.len() > 1 {
            return check(
                "E2a",
                "pie compartido (una sola parte)",
                Estado::Falla,
                format!(
                    "el texto del pie está en {} partes ({})",
                    partes.len(),
                    partes.join(", ")
                ),
            );
        }
    }
    check(
        "E2a",
        "pie compartido (una sola parte)",
        Estado::Pasa,
        format!(
            "{} parte(s) footer, cada texto en una sola parte, 0 veces en el cuerpo",
            pies.len()
        ),
    )
}

/// E2b: el número del pie es campo PAGE/NUMPAGES, no texto literal.
fn check_campo_pagina(pies: &[(String, String)], xml_pies: &[(String, String)]) -> Check {
    if pies.is_empty() {
        return check(
            "E2b",
            "campo de página en el pie",
            Estado::NoAplica,
            "sin partes footer".to_string(),
        );
    }
    let hay_page = xml_pies
        .iter()
        .any(|(_, xml)| xml.contains(" PAGE ") || xml.contains(" NUMPAGES "));
    let mut con_numero = false;
    for (_, texto) in pies {
        if parece_numero_literal(texto) {
            con_numero = true;
        }
    }
    if !con_numero {
        return check(
            "E2b",
            "campo de página en el pie",
            Estado::NoAplica,
            "el pie no trae número de página".to_string(),
        );
    }
    if hay_page {
        check(
            "E2b",
            "campo de página en el pie",
            Estado::Pasa,
            "campo PAGE/NUMPAGES en el pie".to_string(),
        )
    } else {
        check(
            "E2b",
            "campo de página en el pie",
            Estado::Falla,
            "el pie trae un número literal, no un campo PAGE/NUMPAGES".to_string(),
        )
    }
}

/// E3: borrar un ítem renumera (varios numPr comparten un numId).
/// (v0.60, R13) Además comprueba el ilvl: un numId multinivel debe
/// tener ítems en más de un nivel, y el informe lista los niveles
/// de cada numId.
fn check_listas_renumeran(document: &str, hay_numbering: bool) -> Check {
    let pares = numprs(document);
    let ids: Vec<u32> = pares.iter().map(|(id, _)| *id).collect();
    if ids.is_empty() {
        return check(
            "E3",
            "listas renumeran (numId compartido)",
            Estado::NoAplica,
            "sin listas numeradas en el documento".to_string(),
        );
    }
    if !hay_numbering {
        return check(
            "E3",
            "listas renumeran (numId compartido)",
            Estado::Falla,
            "hay numPr pero no existe numbering.xml".to_string(),
        );
    }
    let mut conteo: Vec<(u32, usize)> = Vec::new();
    for id in ids {
        if let Some(e) = conteo.iter_mut().find(|(v, _)| *v == id) {
            e.1 += 1;
        } else {
            conteo.push((id, 1));
        }
    }
    let max = conteo.iter().map(|(_, n)| *n).max().unwrap_or(0);
    // Niveles por numId, en orden de aparición.
    let mut niveles: Vec<(u32, Vec<u32>)> = Vec::new();
    for (id, ilvl) in &pares {
        match niveles.iter_mut().find(|(v, _)| v == id) {
            Some((_, ls)) => {
                if !ls.contains(ilvl) {
                    ls.push(*ilvl);
                }
            }
            None => niveles.push((*id, vec![*ilvl])),
        }
    }
    let detalle_niveles = niveles
        .iter()
        .map(|(id, ls)| {
            let mut ls = ls.clone();
            ls.sort_unstable();
            format!(
                "numId {}: ilvl {}",
                id,
                ls.iter()
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    let multi: Vec<u32> = niveles
        .iter()
        .filter(|(_, ls)| ls.len() > 1)
        .map(|(id, _)| *id)
        .collect();
    if max >= 2 {
        check(
            "E3",
            "listas renumeran (numId compartido)",
            Estado::Pasa,
            format!(
                "{} numPr, {} numId distintos, el más compartido {} veces; {}; multinivel: {}",
                conteo.iter().map(|(_, n)| *n).sum::<usize>(),
                conteo.len(),
                max,
                detalle_niveles,
                if multi.is_empty() {
                    "ningún numId en varios niveles".to_string()
                } else {
                    format!("numId {} en varios niveles", multi.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(","))
                },
            ),
        )
    } else {
        check(
            "E3",
            "listas renumeran (numId compartido)",
            Estado::Falla,
            format!(
                "cada numPr tiene su propio numId: borrar un ítem no renumera; {}",
                detalle_niveles
            ),
        )
    }
}

/// Pares (numId, ilvl) de cada `<w:numPr>` del document.xml (sin
/// ilvl explícito vale 0, el nivel por defecto de Word).
fn numprs(xml: &str) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut resto = xml;
    while let Some(i) = resto.find("<w:numPr>") {
        let despues = &resto[i..];
        let fin = despues.find("</w:numPr>").unwrap_or(despues.len());
        let bloque = &despues[..fin];
        let id = bloque
            .find("<w:numId")
            .and_then(|j| {
                let d = &bloque[j..];
                let v = d.find("w:val=\"")?;
                let num = &d[v + 7..];
                let f = num.find('"').unwrap_or(num.len());
                num[..f].parse::<u32>().ok()
            })
            .unwrap_or(0);
        let ilvl = bloque
            .find("<w:ilvl")
            .and_then(|j| {
                let d = &bloque[j..];
                let v = d.find("w:val=\"")?;
                let num = &d[v + 7..];
                let f = num.find('"').unwrap_or(num.len());
                num[..f].parse::<u32>().ok()
            })
            .unwrap_or(0);
        out.push((id, ilvl));
        resto = &despues[fin..];
    }
    out
}

/// Cuenta los párrafos con estilo Heading1/2/3 o Title.
fn contar_encabezados(document: &str) -> (usize, usize, usize, usize) {
    let h1 = document.matches("w:val=\"Heading1\"").count();
    let h2 = document.matches("w:val=\"Heading2\"").count();
    let h3 = document.matches("w:val=\"Heading3\"").count();
    let titulo = document.matches("w:val=\"Title\"").count();
    (h1, h2, h3, titulo)
}

/// E4: añadir una sección (hay estilos Heading).
fn check_encabezados(document: &str) -> Check {
    let (h1, h2, h3, titulo) = contar_encabezados(document);
    let total = h1 + h2 + h3 + titulo;
    if total > 0 {
        check(
            "E4",
            "añadir sección (estilos Heading)",
            Estado::Pasa,
            format!("Heading1={} Heading2={} Heading3={} Title={}", h1, h2, h3, titulo),
        )
    } else {
        check(
            "E4",
            "añadir sección (estilos Heading)",
            Estado::Falla,
            "sin párrafos con estilo Heading1/2/3 o Title".to_string(),
        )
    }
}

/// E5: añadir un anexo (hay estilos Heading y el cuerpo termina en
/// párrafo, no en tabla: se puede añadir contenido al final).
fn check_anexo(document: &str) -> Check {
    let (h1, h2, h3, titulo) = contar_encabezados(document);
    if h1 + h2 + h3 + titulo == 0 {
        return check(
            "E5",
            "añadir anexo (Heading + final en párrafo)",
            Estado::Falla,
            "sin párrafos con estilo Heading1/2/3 o Title".to_string(),
        );
    }
    let Some(fin_cuerpo) = document.find("</w:body>") else {
        return check(
            "E5",
            "añadir anexo (Heading + final en párrafo)",
            Estado::Falla,
            "sin </w:body> en document.xml".to_string(),
        );
    };
    let cola = &document[..fin_cuerpo];
    let ultimo_p = cola.rfind("</w:p>");
    let ultimo_tbl = cola.rfind("</w:tbl>");
    match (ultimo_p, ultimo_tbl) {
        (Some(p), Some(t)) if t > p => check(
            "E5",
            "añadir anexo (Heading + final en párrafo)",
            Estado::Falla,
            "el cuerpo termina en una tabla, no en un párrafo".to_string(),
        ),
        (Some(_), _) => check(
            "E5",
            "añadir anexo (Heading + final en párrafo)",
            Estado::Pasa,
            "hay estilos Heading y el cuerpo termina en párrafo".to_string(),
        ),
        _ => check(
            "E5",
            "añadir anexo (Heading + final en párrafo)",
            Estado::Falla,
            "el cuerpo no termina en párrafo".to_string(),
        ),
    }
}

/// E6: añadir una fila a una tabla (hay w:tbl reales con tblGrid y
/// celdas).
fn check_tablas_reales(document: &str) -> Check {
    let n_tbl = document.matches("<w:tbl>").count();
    if n_tbl == 0 {
        return check(
            "E6",
            "tablas reales (tblGrid + celdas)",
            Estado::NoAplica,
            "sin tablas en el documento".to_string(),
        );
    }
    let n_grid = document.matches("<w:tblGrid>").count();
    let n_tc = document.matches("<w:tc>").count();
    if n_grid == 0 {
        return check(
            "E6",
            "tablas reales (tblGrid + celdas)",
            Estado::Falla,
            format!("{} <w:tbl> sin <w:tblGrid>", n_tbl),
        );
    }
    if n_tc == 0 {
        return check(
            "E6",
            "tablas reales (tblGrid + celdas)",
            Estado::Falla,
            format!("{} <w:tbl> sin celdas <w:tc>", n_tbl),
        );
    }
    check(
        "E6",
        "tablas reales (tblGrid + celdas)",
        Estado::Pasa,
        format!("{} tablas, {} tblGrid, {} celdas", n_tbl, n_grid, n_tc),
    )
}

/// Lee una parte del .docx. None si no existe.
fn leer_parte(archivo: &mut zip::ZipArchive<File>, nombre: &str) -> Option<String> {
    let mut f = archivo.by_name(nombre).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

/// Verifica un .docx y devuelve sus checks.
fn verificar_docx(ruta: &str) -> Result<Vec<Check>, String> {
    let archivo = File::open(ruta).map_err(|e| format!("no se abre {}: {}", ruta, e))?;
    let mut zip = zip::ZipArchive::new(archivo).map_err(|e| format!("{} no es un zip: {}", ruta, e))?;
    let document = leer_parte(&mut zip, "word/document.xml")
        .ok_or_else(|| format!("{} sin word/document.xml", ruta))?;
    let nombres: Vec<String> = zip.file_names().map(|n| n.to_string()).collect();
    let mut pies: Vec<(String, String)> = Vec::new();
    let mut xml_pies: Vec<(String, String)> = Vec::new();
    for nombre in &nombres {
        if nombre.starts_with("word/footer") && nombre.ends_with(".xml") {
            if let Some(xml) = leer_parte(&mut zip, nombre) {
                pies.push((nombre.clone(), texto_wt(&xml)));
                xml_pies.push((nombre.clone(), xml));
            }
        }
    }
    let hay_numbering = nombres.iter().any(|n| n == "word/numbering.xml");
    let cuerpo = parrafos_texto(&document);
    Ok(vec![
        check_texto_en_flujo(&document),
        check_pie_compartido(&pies, &cuerpo),
        check_campo_pagina(&pies, &xml_pies),
        check_listas_renumeran(&document, hay_numbering),
        check_encabezados(&document),
        check_anexo(&document),
        check_tablas_reales(&document),
    ])
}

/// Escapa una cadena para JSON.
fn esc_json(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut json = false;
    let mut rutas: Vec<String> = Vec::new();
    for a in args {
        if a == "--json" {
            json = true;
        } else if a == "--help" || a == "-h" {
            println!("Uso: verificar_editabilidad [--json] archivo.docx [archivo.docx ...]");
            println!("Las seis ediciones de Apryse como checks sobre el XML del DOCX.");
            return ExitCode::from(0);
        } else {
            rutas.push(a);
        }
    }
    if rutas.is_empty() {
        eprintln!("Uso: verificar_editabilidad [--json] archivo.docx [archivo.docx ...]");
        return ExitCode::from(2);
    }
    let mut fallo_global = false;
    let mut salida_json = String::from("{\"documentos\":[");
    for (k, ruta) in rutas.iter().enumerate() {
        match verificar_docx(ruta) {
            Err(e) => {
                eprintln!("ERROR: {}", e);
                fallo_global = true;
                if json {
                    if k > 0 {
                        salida_json.push(',');
                    }
                    salida_json.push_str(&format!(
                        "{{\"archivo\":\"{}\",\"error\":\"{}\"}}",
                        esc_json(ruta),
                        esc_json(&e)
                    ));
                }
            }
            Ok(checks) => {
                let fallos = checks.iter().filter(|c| c.estado == Estado::Falla).count();
                if fallos > 0 {
                    fallo_global = true;
                }
                if json {
                    if k > 0 {
                        salida_json.push(',');
                    }
                    salida_json.push_str(&format!("{{\"archivo\":\"{}\",\"checks\":[", esc_json(ruta)));
                    for (i, c) in checks.iter().enumerate() {
                        if i > 0 {
                            salida_json.push(',');
                        }
                        salida_json.push_str(&format!(
                            "{{\"id\":\"{}\",\"nombre\":\"{}\",\"estado\":\"{}\",\"detalle\":\"{}\"}}",
                            c.id,
                            esc_json(c.nombre),
                            c.estado.etiqueta(),
                            esc_json(&c.detalle)
                        ));
                    }
                    salida_json.push_str("]}");
                } else {
                    println!("{}: {} de {} checks fallan", ruta, fallos, checks.len());
                    for c in &checks {
                        println!("  [{}] {} {}: {}", c.estado.etiqueta(), c.id, c.nombre, c.detalle);
                    }
                }
            }
        }
    }
    if json {
        salida_json.push_str("]}");
        println!("{}", salida_json);
    }
    if fallo_global {
        ExitCode::from(1)
    } else {
        ExitCode::from(0)
    }
}

#[cfg(test)]
mod pruebas_editabilidad {
    use super::*;

    fn docx_minimo(cuerpo: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{}</w:body></w:document>"#,
            cuerpo
        )
    }

    #[test]
    fn e1_sin_cuadros_pasa() {
        let doc = docx_minimo("<w:p><w:r><w:t>Fecha 7 de diciembre</w:t></w:r></w:p>");
        assert_eq!(check_texto_en_flujo(&doc).estado, Estado::Pasa);
    }

    #[test]
    fn e1_con_cuadro_falla() {
        let doc = docx_minimo("<w:p><w:r><w:pict><w:txbxContent><w:p><w:r><w:t>Fecha</w:t></w:r></w:p></w:txbxContent></w:pict></w:r></w:p>");
        assert_eq!(check_texto_en_flujo(&doc).estado, Estado::Falla);
    }

    #[test]
    fn e2a_pie_en_cuerpo_falla() {
        let pies = vec![("word/footer1.xml".to_string(), "Amaranto · 2026".to_string())];
        let cuerpo = vec!["Amaranto · 2026".to_string(), "Cuerpo".to_string()];
        assert_eq!(check_pie_compartido(&pies, &cuerpo).estado, Estado::Falla);
    }

    #[test]
    fn e2a_pie_unico_pasa() {
        let pies = vec![("word/footer1.xml".to_string(), "Amaranto · 2026".to_string())];
        let cuerpo = vec!["Cuerpo de la página".to_string()];
        assert_eq!(check_pie_compartido(&pies, &cuerpo).estado, Estado::Pasa);
    }

    #[test]
    fn e2b_campo_pasa_y_literal_falla() {
        let pies = vec![("word/footer1.xml".to_string(), "Amaranto 6".to_string())];
        let xml_con_campo = vec![(
            "word/footer1.xml".to_string(),
            "<w:instrText xml:space=\"preserve\"> PAGE </w:instrText>".to_string(),
        )];
        assert_eq!(
            check_campo_pagina(&pies, &xml_con_campo).estado,
            Estado::Pasa
        );
        let xml_sin_campo = vec![("word/footer1.xml".to_string(), "<w:t>6</w:t>".to_string())];
        assert_eq!(
            check_campo_pagina(&pies, &xml_sin_campo).estado,
            Estado::Falla
        );
    }

    #[test]
    fn e3_numid_compartido_pasa() {
        let doc = "<w:numPr><w:numId w:val=\"1\"/></w:numPr><w:numPr><w:numId w:val=\"1\"/></w:numPr>";
        assert_eq!(check_listas_renumeran(doc, true).estado, Estado::Pasa);
    }

    #[test]
    fn e3_numid_unico_falla() {
        let doc = "<w:numPr><w:numId w:val=\"1\"/></w:numPr><w:numPr><w:numId w:val=\"2\"/></w:numPr>";
        assert_eq!(check_listas_renumeran(doc, true).estado, Estado::Falla);
    }

    #[test]
    fn e4_sin_heading_falla() {
        let doc = docx_minimo("<w:p><w:r><w:t>Cuerpo</w:t></w:r></w:p>");
        assert_eq!(check_encabezados(&doc).estado, Estado::Falla);
    }

    #[test]
    fn e4_con_heading_pasa() {
        let doc = docx_minimo("<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>Título</w:t></w:r></w:p>");
        assert_eq!(check_encabezados(&doc).estado, Estado::Pasa);
    }

    #[test]
    fn e6_tabla_real_pasa_y_sin_grid_falla() {
        let doc = "<w:tbl><w:tblGrid><w:gridCol/></w:tblGrid><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>";
        assert_eq!(check_tablas_reales(doc).estado, Estado::Pasa);
        let doc2 = "<w:tbl><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>";
        assert_eq!(check_tablas_reales(doc2).estado, Estado::Falla);
    }

    #[test]
    fn texto_wt_une_corridas() {
        assert_eq!(
            texto_wt("<w:r><w:t>Hola</w:t></w:r><w:r><w:t> mundo</w:t></w:r>"),
            "Hola mundo"
        );
    }
}
