//! Verificación contra el documento renderizado (v0.74, R63).
//!
//! Qué pasa, por qué pasa: VERA compara el plano DECLARADO (lo que
//! el motor escribió en el .docx) contra el PDF, y el plano puede
//! estar perfecto mientras el render sale mal — cápsulas vacías
//! con las letras tapadas detrás, títulos en la página equivocada,
//! una rejilla de diagrama visible como tabla — porque esos
//! defectos nacen al paginar y pintar, no al declarar. Esta fase
//! renderiza el borrador con el renderizador de PRUEBA (WordCraft
//! CLI, declarado como tal: no es Word y no forma parte del motor)
//! y cuenta las desviaciones visibles con número, para que el
//! reporte de cada conversión lleve la métrica y la siguiente
//! reinterpretación de VERA (R64–R66) se ordene contra algo
//! medido en el render, no solo en el plano.
//!
//! Qué se cuenta (general, para cualquier PDF; las palabras del
//! original y las del PDF renderizado se extraen con NUESTRO
//! lector PDF y la misma regla de líneas de la verificación):
//! - páginas renderizadas frente a páginas del PDF;
//! - palabras del PDF que no aparecen en el render (no visibles:
//!   perdidas, tapadas o fuera de página);
//! - palabras que aparecen pero en otra página (corrimiento de
//!   contenido entre páginas);
//! - formas con texto esperado cuyo texto no se puede asignar en
//!   el render (cápsula vacía / texto tapado, en la medida en que
//!   la extracción lo ve);
//! - tablas que trae el Word (la rejilla visible; si es tabla de
//!   datos o rejilla de diagrama lo decide la semántica R65, cuyo
//!   conteo va en la línea de VERA del reporte).
//!
//! Límites honestos:
//! - El renderizador es dependencia externa de prueba: sin él la
//!   métrica NO se inventa, el reporte declara «no medida» y el
//!   motivo. Se activa con `--verificar-render` (o el subcomando
//!   `verificar-render`) porque renderizar tarda y en el teléfono
//!   no hay WordCraft; la comprobación final sigue siendo el Word
//!   real del usuario.
//! - La extracción de texto del render no ve píxeles: un texto
//!   dibujado y luego tapado por una forma opaca puede seguir
//!   extrayéndose y no contar como tapado. Eso lo miran vera-ojos
//!   (píxeles) y el teléfono; esta métrica cuenta lo que la
//!   extracción del render pierde o mueve de página.
//! - La asignación palabra a palabra es por multiconjunto con
//!   normalización (minúsculas, sin puntuación de borde): un
//!   título con tracking que el original parte en letras y el
//!   render junta (o al revés) puede contar como no visible
//!   aunque se vea; el detalle lista ejemplos para juzgarlo.

use crate::config::Config;
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;

/// Métrica de desviaciones visibles en el render (v0.74, R63).
#[derive(Debug, Clone, Default)]
pub struct MetricaRender {
    pub paginas_pdf: usize,
    pub paginas_render: usize,
    pub palabras_pdf: usize,
    pub palabras_render: usize,
    /// Palabras del PDF sin asignación en el render.
    pub no_visibles: usize,
    /// Palabras asignadas en una página distinta a la del PDF.
    pub en_otra_pagina: usize,
    /// Formas del Word con texto (txbxContent no vacío).
    pub formas_con_texto: usize,
    /// De ellas, las cuyo texto no se asigna en el render.
    pub formas_vacias: usize,
    /// Tablas que trae el Word renderizado.
    pub tablas_docx: usize,
    /// (v0.77, R86) Palabras medidas en posición (misma página,
    /// asignadas por cercanía) y de ellas las fuera de sitio:
    /// centro a más de 3 pt del original en X o en Y. Es lo que
    /// VERA no veía: el plano declarado puede estar bien y el
    /// render desplazar la palabra.
    pub palabras_medidas: usize,
    pub fuera_de_sitio: usize,
    /// (v0.84, R123) Total de palabras con posición en el PDF:
    /// el denominador honesto de «en su sitio» (antes solo
    /// contaban las que tenían pareja en la misma página y el
    /// resto desaparecía de la fracción).
    pub palabras_posicion_total: usize,
    /// Ejemplos (tope 20): «palabra» no visible / en otra página /
    /// forma vacía, para juzgar si es defecto o artefacto.
    pub detalle: Vec<String>,
}

impl MetricaRender {
    /// Total de desviaciones visibles contadas: diferencia de
    /// páginas + no visibles + otra página + formas vacías +
    /// fuera de sitio (R86). Las tablas no suman (una tabla de
    /// datos legítima no es desviación; la rejilla la cuenta la
    /// semántica R65).
    pub fn desviaciones(&self) -> usize {
        self.paginas_pdf.abs_diff(self.paginas_render)
            + self.no_visibles
            + self.en_otra_pagina
            + self.formas_vacias
            + self.fuera_de_sitio
    }

    /// Línea de reporte, con el renderizador declarado como de
    /// prueba (nunca se presenta como Word real).
    pub fn como_texto(&self) -> String {
        format!(
            "Verificación renderizada (render de prueba WordCraft, no Word real): {} página(s) renderizadas frente a {} del PDF; {} palabras en el render frente a {} en el PDF; desviaciones visibles: {} ({} palabra(s) no visible(s), {} en página distinta, {} forma(s) con texto que salen vacía(s) de {} con texto; {} tabla(s) en el Word); palabras en su sitio (≤3 pt): {}/{}",
            self.paginas_render,
            self.paginas_pdf,
            self.palabras_render,
            self.palabras_pdf,
            self.desviaciones(),
            self.no_visibles,
            self.en_otra_pagina,
            self.formas_vacias,
            self.formas_con_texto,
            self.tablas_docx,
            self.palabras_medidas.saturating_sub(self.fuera_de_sitio),
            if self.palabras_posicion_total > 0 {
                self.palabras_posicion_total
            } else {
                self.palabras_medidas
            }
        )
    }
}

/// Normaliza una palabra para asignarla entre original y render:
/// minúsculas y sin puntuación de borde. Vacía si era solo
/// puntuación (flechas y separadores no cuentan como palabra).
fn normalizar(palabra: &str) -> String {
    palabra
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

fn palabras_normalizadas(paginas: &[Vec<String>]) -> Vec<Vec<String>> {
    paginas
        .iter()
        .map(|p| {
            p.iter()
                .map(|w| normalizar(w))
                .filter(|w| !w.is_empty())
                .collect()
        })
        .collect()
}

/// Comparación pura (v0.74, R63): palabras por página del original
/// y del render, textos de forma del Word y tablas del Word.
/// Asignación voraz en dos pasadas: primero misma página, luego
/// cualquier página (esa segunda pasada es el corrimiento).
pub fn comparar_render(
    original: &[Vec<String>],
    render: &[Vec<String>],
    textos_forma: &[String],
    tablas_docx: usize,
) -> MetricaRender {
    let orig = palabras_normalizadas(original);
    let rend = palabras_normalizadas(render);
    let mut m = MetricaRender {
        paginas_pdf: original.len(),
        paginas_render: render.len(),
        palabras_pdf: orig.iter().map(|p| p.len()).sum(),
        palabras_render: rend.iter().map(|p| p.len()).sum(),
        tablas_docx,
        ..Default::default()
    };
    // Existencias del render: palabra -> páginas donde queda una.
    let mut existencias: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, pagina) in rend.iter().enumerate() {
        for w in pagina {
            existencias.entry(w.clone()).or_default().push(i);
        }
    }
    // Pasada 1: misma página. Lo no asignado espera a la pasada 2.
    let mut pendientes: Vec<(usize, String)> = Vec::new();
    for (i, pagina) in orig.iter().enumerate() {
        for w in pagina {
            let asignada = match existencias.get_mut(w) {
                Some(paginas) => match paginas.iter().position(|&p| p == i) {
                    Some(pos) => {
                        paginas.remove(pos);
                        true
                    }
                    None => false,
                },
                None => false,
            };
            if !asignada {
                pendientes.push((i, w.clone()));
            }
        }
    }
    // Pasada 2: otra página (corrimiento) o no visible.
    for (i, w) in pendientes {
        match existencias.get_mut(&w) {
            Some(paginas) if !paginas.is_empty() => {
                let destino = paginas.remove(0);
                m.en_otra_pagina += 1;
                if m.detalle.len() < 20 {
                    m.detalle.push(format!(
                        "«{}» en la pág. {} del render, pág. {} en el PDF",
                        w,
                        destino + 1,
                        i + 1
                    ));
                }
            }
            _ => {
                m.no_visibles += 1;
                if m.detalle.len() < 20 {
                    m.detalle.push(format!("«{}» (pág. {} del PDF) no se ve en el render", w, i + 1));
                }
            }
        }
    }
    // Formas con texto: su texto se asigna contra una copia de las
    // existencias totales del render (las formas se juzgan entre
    // ellas; el cuerpo puede compartir palabras y robar alguna,
    // límite declarado en la cabecera del módulo).
    let mut existencias_forma: HashMap<String, usize> = HashMap::new();
    for pagina in &rend {
        for w in pagina {
            *existencias_forma.entry(w.clone()).or_insert(0) += 1;
        }
    }
    for texto in textos_forma {
        let palabras: Vec<String> = texto
            .split_whitespace()
            .map(normalizar)
            .filter(|w| !w.is_empty())
            .collect();
        if palabras.is_empty() {
            continue;
        }
        m.formas_con_texto += 1;
        let mut faltan = 0usize;
        for w in &palabras {
            match existencias_forma.get_mut(w) {
                Some(n) if *n > 0 => *n -= 1,
                _ => faltan += 1,
            }
        }
        // Vacía si falta la mitad o más de su texto en el render.
        if faltan * 2 >= palabras.len() {
            m.formas_vacias += 1;
            if m.detalle.len() < 20 {
                m.detalle
                    .push(format!("forma con texto «{}» sale vacía en el render", texto.trim()));
            }
        }
    }
    m
}

/// Palabras por página de un PDF leído con nuestro lector, con la
/// misma regla de líneas de la verificación (doble pasada).
fn palabras_por_pagina(bytes: &[u8], config: &Config) -> Result<Vec<Vec<String>>, String> {
    let pdf = crate::pdf_entrada::leer_pdf_con_contrasena(bytes, None, config)
        .map_err(|e| format!("no se pudo leer el PDF para la métrica: {}", e))?;
    Ok(pdf
        .paginas
        .iter()
        .map(|p| {
            crate::verificacion::lineas_texto_pagina(p, config)
                .iter()
                .flat_map(|l| l.split_whitespace().map(|w| w.to_string()))
                .collect()
        })
        .collect())
}

/// Palabras con centro por página (v0.77, R86), desde los
/// fragmentos de nuestro lector: un fragmento de varias palabras
/// reparte su ancho por caracteres (aproximación declarada; el
/// criterio de sitio es el mismo de la vara externa: misma
/// página y centro a ≤3 pt en X e Y). Solo palabras con al
/// menos dos caracteres alfanuméricos.
fn palabras_posicion_por_pagina(
    bytes: &[u8],
    config: &Config,
) -> Result<Vec<Vec<(String, f32, f32)>>, String> {
    let pdf = crate::pdf_entrada::leer_pdf_con_contrasena(bytes, None, config)
        .map_err(|e| format!("no se pudo leer el PDF para la métrica: {}", e))?;
    Ok(pdf
        .paginas
        .iter()
        .map(|p| {
            // (R86) El original puede traer cada letra como
            // fragmento (tracking): se unen fragmentos sin
            // espacios de la misma línea y hueco corto en una
            // palabra con su caja, o la métrica mediría 41
            // palabras de 302 y diría «todas en su sitio».
            let mut frags: Vec<&crate::pdf_entrada::Fragmento> = p
                .fragmentos
                .iter()
                .filter(|f| f.angulo == 0.0 && !f.vertical && !f.texto.trim().is_empty())
                .collect();
            frags.sort_by(|a, b| {
                a.y.partial_cmp(&b.y)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
            });
            let mut tokens: Vec<(String, f32, f32, f32, f32)> = Vec::new();
            for f in frags {
                let sin_espacios = !f.texto.contains(char::is_whitespace);
                if sin_espacios {
                    if let Some(prev) = tokens.last_mut() {
                        let hueco = f.x - (prev.1 + prev.2);
                        if !prev.0.contains(char::is_whitespace)
                            && (f.y - prev.3).abs() <= 1.0
                            && hueco >= -1.0
                            && hueco <= 0.6 * f.tamano.max(prev.4)
                        {
                            prev.0.push_str(&f.texto);
                            prev.2 = f.x + f.ancho - prev.1;
                            continue;
                        }
                    }
                }
                tokens.push((f.texto.clone(), f.x, f.ancho, f.y, f.tamano));
            }
            let mut out = Vec::new();
            for (texto, fx, fancho, fy, ftamano) in &tokens {
                let total = texto.chars().count().max(1) as f32;
                let mut desplazamiento = 0usize;
                for palabra in texto.split_whitespace() {
                    let inicio = texto[desplazamiento..]
                        .find(palabra)
                        .map(|i| desplazamiento + i)
                        .unwrap_or(desplazamiento);
                    let x0 = fx + fancho * (inicio as f32 / total);
                    let ancho_p = fancho * (palabra.chars().count() as f32 / total);
                    desplazamiento = inicio + palabra.len();
                    let norm = normalizar(palabra);
                    if norm.chars().count() >= 2 {
                        out.push((norm, x0 + ancho_p / 2.0, fy - ftamano / 2.0));
                    }
                }
            }
            out
        })
        .collect())
}

/// (v0.77, R86) Cuenta palabras fuera de sitio en el render:
/// cada palabra del original se asigna a la misma palabra más
/// cercana de la misma página del render (sin reusar); si el
/// centro se aparta más de 3 pt en X o en Y, cuenta como fuera
/// de sitio con detalle (página, palabra, dx, dy). Las que no
/// tienen pareja en la página ya las cuentan no_visibles /
/// en_otra_pagina y no se duplican aquí.
pub fn contar_fuera_de_sitio(
    original: &[Vec<(String, f32, f32)>],
    render: &[Vec<(String, f32, f32)>],
    m: &mut MetricaRender,
) {
    m.palabras_posicion_total = original.iter().map(|p| p.len()).sum();
    for (i, pagina) in original.iter().enumerate() {
        let Some(rend) = render.get(i) else { continue };
        let mut usados = vec![false; rend.len()];
        for (w, x, y) in pagina {
            let mut mejor: Option<(usize, f32, f32, f32)> = None;
            for (j, (rw, rx, ry)) in rend.iter().enumerate() {
                if usados[j] || rw != w {
                    continue;
                }
                let dx = rx - x;
                let dy = ry - y;
                let d = dx * dx + dy * dy;
                if mejor.map(|(_, _, _, bd)| d < bd).unwrap_or(true) {
                    mejor = Some((j, dx, dy, d));
                }
            }
            if let Some((j, dx, dy, _)) = mejor {
                usados[j] = true;
                m.palabras_medidas += 1;
                if dx.abs() > 3.0 || dy.abs() > 3.0 {
                    m.fuera_de_sitio += 1;
                    if m.detalle.len() < 20 {
                        m.detalle.push(format!(
                            "«{}» fuera de sitio en la pág. {} (dx {:+.1} pt, dy {:+.1} pt)",
                            w,
                            i + 1,
                            dx,
                            dy
                        ));
                    }
                }
            }
        }
    }
}

/// Textos de forma (txbxContent) y número de tablas del .docx,
/// releídos de su document.xml.
fn formas_y_tablas_docx(docx: &[u8]) -> (Vec<String>, usize) {
    let mut textos = Vec::new();
    let mut tablas = 0usize;
    if let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(docx)) {
        if let Ok(mut entrada) = zip.by_name("word/document.xml") {
            let mut xml = String::new();
            if entrada.read_to_string(&mut xml).is_ok() {
                tablas = xml.matches("<w:tbl>").count();
                // Cada txbxContent: texto de sus w:t concatenado.
                let mut resto = xml.as_str();
                while let Some(inicio) = resto.find("<wps:txbx>") {
                    let desde = &resto[inicio..];
                    let fin = desde.find("</wps:txbx>").unwrap_or(desde.len());
                    let bloque = &desde[..fin];
                    let mut texto = String::new();
                    let mut r = bloque;
                    // `<w:t>` o `<w:t ` exactos: `<w:t` a secas
                    // también casa con `<w:txbxContent>` y el texto
                    // saldría XML, no el nombre de la forma.
                    while let Some(i) = r
                        .find("<w:t>")
                        .into_iter()
                        .chain(r.find("<w:t "))
                        .min()
                    {
                        let tras = &r[i..];
                        if let Some(cierre) = tras.find('>') {
                            let contenido = &tras[cierre + 1..];
                            if let Some(fin_t) = contenido.find("</w:t>") {
                                if !texto.is_empty() {
                                    texto.push(' ');
                                }
                                texto.push_str(&contenido[..fin_t]);
                                r = &contenido[fin_t..];
                                continue;
                            }
                        }
                        break;
                    }
                    if !texto.trim().is_empty() {
                        textos.push(texto);
                    }
                    resto = &desde[fin.min(desde.len())..];
                    if resto.is_empty() {
                        break;
                    }
                }
            }
        }
    }
    (textos, tablas)
}

/// Localiza el CLI de WordCraft (renderizador de prueba): en
/// `$WORDCRAFT_CLI`, en el PATH o en la instalación conocida de
/// `~/workspace/wordcraft/`. Misma resolución que vera-ojos (R26).
pub fn buscar_renderizador() -> Result<PathBuf, String> {
    resolver_renderizador(std::env::var("WORDCRAFT_CLI").ok())
}

fn resolver_renderizador(env_cli: Option<String>) -> Result<PathBuf, String> {
    if let Some(ruta) = env_cli {
        let p = PathBuf::from(&ruta);
        if p.exists() {
            return Ok(p);
        }
        return Err(format!("WORDCRAFT_CLI apunta a {} pero no existe", ruta));
    }
    if let Ok(salida) = std::process::Command::new("wordcraft-cli")
        .arg("--version")
        .output()
    {
        if salida.status.success() {
            return Ok(PathBuf::from("wordcraft-cli"));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let p = PathBuf::from(home)
            .join("workspace/wordcraft/bin/wordcraft-0.20.1-linux-x86_64/bin/wordcraft-cli");
        if p.exists() {
            return Ok(p);
        }
    }
    Err("no se encontró el renderizador de prueba `wordcraft-cli` (PATH o $WORDCRAFT_CLI)".to_string())
}

/// Fase completa (v0.74, R63): renderiza el .docx con WordCraft a
/// un PDF temporal y cuenta las desviaciones visibles contra el
/// PDF original. Un fallo aquí NO tumba la conversión: devuelve
/// Err con el motivo y el reporte declara la métrica no medida.
pub fn verificar_render(
    pdf_original: &[u8],
    docx: &[u8],
    config: &Config,
) -> Result<MetricaRender, String> {
    let renderizador = buscar_renderizador()?;
    let dir = std::env::temp_dir().join(format!(
        "nwish-verificar-render-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).map_err(|e| format!("sin carpeta temporal: {}", e))?;
    let resultado = (|| {
        let ruta_docx = dir.join("borrador.docx");
        let ruta_pdf = dir.join("render.pdf");
        std::fs::write(&ruta_docx, docx).map_err(|e| format!("no se escribió el borrador: {}", e))?;
        let salida = std::process::Command::new(&renderizador)
            .arg("convert")
            .arg(&ruta_docx)
            .arg(&ruta_pdf)
            .output()
            .map_err(|e| format!("no se pudo ejecutar el renderizador de prueba: {}", e))?;
        if !salida.status.success() {
            return Err(format!(
                "el renderizador de prueba falló: {}",
                String::from_utf8_lossy(&salida.stderr).trim()
            ));
        }
        let render_bytes =
            std::fs::read(&ruta_pdf).map_err(|e| format!("el render no dejó PDF: {}", e))?;
        let original = palabras_por_pagina(pdf_original, config)?;
        let render = palabras_por_pagina(&render_bytes, config)?;
        let (textos_forma, tablas) = formas_y_tablas_docx(docx);
        let mut m = comparar_render(&original, &render, &textos_forma, tablas);
        // (v0.77, R86) Posición intra-página: lo que se ve, no
        // solo lo que el plano declara.
        let orig_pos = palabras_posicion_por_pagina(pdf_original, config)?;
        let rend_pos = palabras_posicion_por_pagina(&render_bytes, config)?;
        contar_fuera_de_sitio(&orig_pos, &rend_pos, &mut m);
        Ok(m)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    resultado
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn paginas(p: &[&[&str]]) -> Vec<Vec<String>> {
        p.iter()
            .map(|pagina| pagina.iter().map(|w| w.to_string()).collect())
            .collect()
    }

    #[test]
    fn r63_render_identico_sin_desviaciones() {
        let orig = paginas(&[&["Hola", "mundo"], &["Segunda", "página"]]);
        let m = comparar_render(&orig, &orig.clone(), &["Hola".to_string()], 0);
        assert_eq!(m.desviaciones(), 0);
        assert_eq!(m.formas_con_texto, 1);
        assert_eq!(m.formas_vacias, 0);
    }

    #[test]
    fn r63_palabra_no_visible_y_otra_pagina() {
        // «tapada» no sale en el render; «título» cayó en la pág. 2.
        let orig = paginas(&[&["Título", "tapada", "visible"], &["cuerpo"]]);
        let rend = paginas(&[&["visible"], &["cuerpo", "Título"]]);
        let m = comparar_render(&orig, &rend, &[], 0);
        assert_eq!(m.no_visibles, 1);
        assert_eq!(m.en_otra_pagina, 1);
        assert_eq!(m.desviaciones(), 2);
    }

    #[test]
    fn r63_forma_vacia_en_render() {
        // La cápsula declara «Nombre Largo» y el render no lo trae:
        // forma vacía. La otra forma sí se ve.
        let orig = paginas(&[&["Nombre", "Largo", "Otro"]]);
        let rend = paginas(&[&["Otro"]]);
        let m = comparar_render(
            &orig,
            &rend,
            &["Nombre Largo".to_string(), "Otro".to_string()],
            3,
        );
        assert_eq!(m.formas_con_texto, 2);
        assert_eq!(m.formas_vacias, 1);
        assert_eq!(m.tablas_docx, 3);
    }

    #[test]
    fn r63_repaginacion_cuenta() {
        let orig = paginas(&[&["uno"], &["dos"]]);
        let rend = paginas(&[&["uno"], &["dos"], &[]]);
        let m = comparar_render(&orig, &rend, &[], 0);
        assert_eq!(m.paginas_render, 3);
        assert_eq!(m.desviaciones(), 1);
    }

    #[test]
    fn r63_normalizacion_puntuacion_y_caso() {
        let orig = paginas(&[&["«Hola»,", "→", "MUNDO."]]);
        let rend = paginas(&[&["hola", "mundo"]]);
        let m = comparar_render(&orig, &rend, &[], 0);
        assert_eq!(m.palabras_pdf, 2);
        assert_eq!(m.desviaciones(), 0);
    }

    #[test]
    fn r63_texto_de_forma_no_confunde_txbxcontent() {
        // El texto de la forma es «Abrahán», no el XML que lo
        // envuelve: `<w:t` también casa con `<w:txbxContent>`.
        use std::io::Write;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            zip.start_file("word/document.xml", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(
                b"<w:document><wps:txbx><w:txbxContent><w:p><w:r><w:t>Abrah\xc3\xa1n</w:t></w:r></w:p></w:txbxContent></wps:txbx><w:tbl></w:tbl></w:document>",
            )
            .unwrap();
            zip.finish().unwrap();
        }
        let (textos, tablas) = formas_y_tablas_docx(&buf);
        assert_eq!(textos, vec!["Abrahán".to_string()]);
        assert_eq!(tablas, 1);
    }

    #[test]
    fn r86_fuera_de_sitio_cuenta_con_detalle() {
        let orig = vec![vec![
            ("hola".to_string(), 100.0, 100.0),
            ("mundo".to_string(), 200.0, 100.0),
            ("repetida".to_string(), 100.0, 200.0),
            ("repetida".to_string(), 300.0, 200.0),
        ]];
        let rend = vec![vec![
            ("hola".to_string(), 101.0, 102.0),
            ("mundo".to_string(), 220.0, 100.0),
            ("repetida".to_string(), 300.0, 200.0),
            ("repetida".to_string(), 100.0, 200.0),
        ]];
        let mut m = MetricaRender::default();
        contar_fuera_de_sitio(&orig, &rend, &mut m);
        assert_eq!(m.palabras_medidas, 4);
        assert_eq!(m.fuera_de_sitio, 1);
        assert!(m.detalle[0].contains("mundo"));
        assert_eq!(m.desviaciones(), 1);
    }

    #[test]
    fn r123_denominador_en_sitio_es_el_total_del_pdf() {
        // (v0.84, R123) Una palabra en otra página no sale del
        // denominador: en sitio sobre el total con posición.
        let orig = vec![
            vec![
                ("hola".to_string(), 100.0, 100.0),
                ("movida".to_string(), 100.0, 200.0),
            ],
            vec![("cuerpo".to_string(), 100.0, 100.0)],
        ];
        let rend = vec![
            vec![("hola".to_string(), 100.0, 100.0)],
            vec![
                ("cuerpo".to_string(), 100.0, 100.0),
                ("movida".to_string(), 100.0, 200.0),
            ],
        ];
        let mut m = MetricaRender::default();
        contar_fuera_de_sitio(&orig, &rend, &mut m);
        assert_eq!(m.palabras_posicion_total, 3);
        assert!(m.como_texto().contains("2/3"), "{}", m.como_texto());
    }

    #[test]
    fn r63_renderizador_ausente_se_declara() {
        let r = resolver_renderizador(Some("/no/existe/wordcraft-cli".to_string()));
        assert!(r.is_err());
    }
}
