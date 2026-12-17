//! VERA con ojos — herramienta aparte de verificación visual (v0.45).
//!
//! Renderiza el .docx con WordCraft a PDF y el PDF
//! original con pdftoppm, y compara las IMÁGENES (no la geometría
//! declarada): por página y por zona, con detectores para la banda
//! del membrete, el título solapado y los renglones partidos. Es una
//! herramienta APARTE del flujo de conversión: no toca `nwish`, no
//! cambia sus códigos de salida y no se ejecuta durante la
//! conversión. Se corre a mano después de convertir.
//!
//! Uso:
//!   vera-ojos original.pdf convertido.docx [--dpi 100]
//!       [--paginas 1,2,100,370] [--salida informe.txt]
//!       [--overlay DIR] [--mantener-png DIR]
//!
//! Requiere en el PATH: `wordcraft-cli` (WordCraft, el renderizador
//! de pruebas; se busca también en `$WORDCRAFT_CLI` y en la
//! instalación conocida de `~/workspace/wordcraft/`), `pdftoppm`,
//! `pdftotext` y `pdfinfo` (poppler-utils). Ya NO usa LibreOffice
//! para comparar imágenes (v0.61, R26, orden del usuario
//! 2026-12-09): WordCraft es el renderizador de pruebas y el
//! teléfono del usuario en Word real sigue siendo la comprobación
//! final. El trabajo temporal (el PDF del Word) vive en el
//! directorio temporal del sistema (`TMPDIR` o /tmp): si /tmp está
//! lleno, corre con `TMPDIR=~/workspace/... vera-ojos ...`.
//!
//! Códigos de salida: 0 = sin desajustes visuales; 2 = se
//! encontraron desajustes (el informe dice cuáles, con página y
//! región); 1 = error (falta una herramienta, no se pudo renderizar).
//!
//! Páginas muestreadas (si no se pasa --paginas): la 1, la 2 y 6
//! repartidas por todo el documento (8 en total). La comparación
//! por zonas solo se hace en la página 1: si el Word repagina, a
//! partir de la página 2 el contenido se desplaza y comparar por
//! índice enfrentaría páginas distintas. Los detectores de banda y
//! de renglones partidos no necesitan alinear contenido (la banda se
//! repite en todas las páginas; los renglones se cuentan dentro de
//! cada render), así que valen en cualquier página muestreada.

use nwish::vera_ojos::*;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{exit, Command};

/// Rejilla de la comparación por zonas (página 1).
const ZONAS_FILAS: usize = 6;
const ZONAS_COLS: usize = 4;

fn buscar_flag(args: &[String], flag: &str) -> Option<String> {
    let mut i = 1;
    while i + 1 < args.len() {
        if args[i] == flag {
            return Some(args[i + 1].clone());
        }
        i += 1;
    }
    None
}

fn tiene_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn ejecutar(programa: &str, args: &[&str]) -> Result<std::process::Output, String> {
    Command::new(programa)
        .args(args)
        .output()
        .map_err(|e| format!("no se pudo ejecutar `{}`: {}", programa, e))
}

/// Localiza el CLI de WordCraft (v0.61, R26): en `$WORDCRAFT_CLI`,
/// en el PATH (`wordcraft-cli`) o en la instalación conocida de
/// `~/workspace/wordcraft/`. Devuelve la ruta a usar.
fn buscar_wordcraft() -> Result<PathBuf, String> {
    resolver_wordcraft(std::env::var("WORDCRAFT_CLI").ok())
}

/// Resolución pura (testeable): `env_cli` es el valor de
/// `$WORDCRAFT_CLI`, si lo hay.
fn resolver_wordcraft(env_cli: Option<String>) -> Result<PathBuf, String> {
    if let Some(ruta) = env_cli {
        let p = PathBuf::from(&ruta);
        if p.exists() {
            return Ok(p);
        }
        return Err(format!(
            "WORDCRAFT_CLI apunta a {} pero no existe",
            ruta
        ));
    }
    // En el PATH.
    if let Ok(salida) = Command::new("wordcraft-cli").arg("--version").output() {
        if salida.status.success() {
            return Ok(PathBuf::from("wordcraft-cli"));
        }
    }
    // Instalación conocida del workspace.
    if let Ok(home) = std::env::var("HOME") {
        let p = PathBuf::from(home)
            .join("workspace/wordcraft/bin/wordcraft-0.20.1-linux-x86_64/bin/wordcraft-cli");
        if p.exists() {
            return Ok(p);
        }
    }
    Err("no se encontró `wordcraft-cli`: ponlo en el PATH o en $WORDCRAFT_CLI (WordCraft v0.20.1 en ~/workspace/wordcraft/bin/)".to_string())
}

fn paginas_pdf(ruta: &Path) -> Result<u32, String> {
    let salida = ejecutar("pdfinfo", &[ruta.to_string_lossy().as_ref()])?;
    if !salida.status.success() {
        return Err(format!(
            "pdfinfo falló sobre {}: {}",
            ruta.display(),
            String::from_utf8_lossy(&salida.stderr)
        ));
    }
    let texto = String::from_utf8_lossy(&salida.stdout);
    for linea in texto.lines() {
        if let Some(resto) = linea.strip_prefix("Pages:") {
            if let Ok(n) = resto.trim().parse::<u32>() {
                return Ok(n);
            }
        }
    }
    Err(format!("pdfinfo no dio el número de páginas de {}", ruta.display()))
}

/// Renderiza UNA página de un PDF a PNG con pdftoppm y la devuelve
/// en gris junto con los bytes del PNG (para --mantener-png).
/// `dir` es el directorio temporal de trabajo.
fn render_pagina(pdf: &Path, pagina: u32, dpi: u32, dir: &Path) -> Result<(ImagenGris, Vec<u8>), String> {
    let prefijo = dir.join(format!("p{}", pagina));
    let salida = ejecutar(
        "pdftoppm",
        &[
            "-r",
            &dpi.to_string(),
            "-png",
            "-f",
            &pagina.to_string(),
            "-l",
            &pagina.to_string(),
            pdf.to_string_lossy().as_ref(),
            prefijo.to_string_lossy().as_ref(),
        ],
    )?;
    if !salida.status.success() {
        return Err(format!(
            "pdftoppm falló en la página {} de {}: {}",
            pagina,
            pdf.display(),
            String::from_utf8_lossy(&salida.stderr)
        ));
    }
    // pdftoppm numera con ceros: p-000001.png (según las páginas).
    let mut png: Option<PathBuf> = None;
    if let Ok(entradas) = std::fs::read_dir(dir) {
        for e in entradas.flatten() {
            let nombre = e.file_name().to_string_lossy().to_string();
            if nombre.starts_with(&format!("p{}-", pagina)) && nombre.ends_with(".png") {
                png = Some(e.path());
                break;
            }
        }
    }
    let png = png.ok_or_else(|| {
        format!(
            "pdftoppm no dejó el PNG de la página {} de {}",
            pagina,
            pdf.display()
        )
    })?;
    let bytes = std::fs::read(&png)
        .map_err(|e| format!("no se pudo leer {}: {}", png.display(), e))?;
    let _ = std::fs::remove_file(&png);
    Ok((ImagenGris::desde_bytes(&bytes)?, bytes))
}

/// Renglones de texto por página según `pdftotext` (una línea de
/// salida = un renglón visual, páginas separadas por \x0c). Es la
/// medida del render: lo que Word dibuja de verdad, no lo que el
/// .docx declara. Un nombre partido en dos renglones suma una línea
/// aquí aunque el .docx traiga una sola celda.
fn lineas_por_pagina(pdf: &Path) -> Result<Vec<usize>, String> {
    let salida = ejecutar("pdftotext", &[pdf.to_string_lossy().as_ref(), "-"])?;
    if !salida.status.success() {
        return Err(format!(
            "pdftotext falló sobre {}: {}",
            pdf.display(),
            String::from_utf8_lossy(&salida.stderr)
        ));
    }
    let texto = String::from_utf8_lossy(&salida.stdout);
    let mut paginas: Vec<usize> = Vec::new();
    for pagina in texto.split('\x0c') {
        let n = pagina
            .lines()
            .filter(|l| !l.trim().is_empty())
            .count();
        paginas.push(n);
    }
    // El último trozo tras el \x0c final es vacío: no es una página.
    while paginas.last() == Some(&0) {
        paginas.pop();
    }
    Ok(paginas)
}

/// Páginas a muestrear por defecto: la 1, la 2 y 6 repartidas por
/// todo el documento.
fn paginas_por_defecto(total: u32) -> Vec<u32> {
    let mut paginas = vec![1, 2];
    if total > 2 {
        for i in 1..=6 {
            let p = 2 + (total - 2) * i / 7;
            if p > 2 && !paginas.contains(&p) {
                paginas.push(p);
            }
        }
        if !paginas.contains(&total) {
            paginas.push(total);
        }
    }
    paginas.sort_unstable();
    paginas.dedup();
    paginas
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 || tiene_flag(&args, "--ayuda") || tiene_flag(&args, "-h") {
        eprintln!("Uso: vera-ojos original.pdf convertido.docx [--dpi 100] [--paginas 1,2,100] [--salida informe.txt] [--overlay DIR] [--mantener-png DIR]");
        eprintln!("  Compara por píxeles el render del Word (WordCraft) con el PDF original.");
        eprintln!("  Códigos de salida: 0 sin desajustes, 2 con desajustes, 1 error.");
        exit(if args.len() < 3 { 1 } else { 0 });
    }
    let pdf_original = PathBuf::from(&args[1]);
    let docx = PathBuf::from(&args[2]);
    let dpi: u32 = buscar_flag(&args, "--dpi")
        .and_then(|v| v.parse().ok())
        .unwrap_or(100);
    let salida_informe = buscar_flag(&args, "--salida").map(PathBuf::from);
    let dir_overlay = buscar_flag(&args, "--overlay").map(PathBuf::from);
    let dir_mantener = buscar_flag(&args, "--mantener-png").map(PathBuf::from);
    if let Err(e) = correr(&pdf_original, &docx, dpi, &args, salida_informe, dir_overlay, dir_mantener) {
        eprintln!("vera-ojos: error: {}", e);
        exit(1);
    }
}

fn correr(
    pdf_original: &Path,
    docx: &Path,
    dpi: u32,
    args: &[String],
    salida_informe: Option<PathBuf>,
    dir_overlay: Option<PathBuf>,
    dir_mantener: Option<PathBuf>,
) -> Result<(), String> {
    for (ruta, que) in [(pdf_original, "el PDF original"), (docx, "el .docx")] {
        if !ruta.exists() {
            return Err(format!("no existe {}: {}", que, ruta.display()));
        }
    }
    // Directorio temporal de trabajo (se borra al final, salvo
    // --mantener-png, que lo deja con los renders dentro).
    let base_tmp = std::env::temp_dir().join(format!("vera-ojos-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base_tmp);
    std::fs::create_dir_all(&base_tmp)
        .map_err(|e| format!("no se pudo crear {}: {}", base_tmp.display(), e))?;
    let tmp = &base_tmp;

    let mut informe = String::new();
    let mut desajustes: Vec<DesajusteVisual> = Vec::new();
    let mut notas: Vec<String> = Vec::new();
    let resultado = (|| -> Result<(), String> {
        // 1) Render del Word: .docx -> PDF con WordCraft (v0.61,
        // R26). WordCraft escribe el PDF en la ruta dada (no elige
        // el nombre como hacía LibreOffice con --outdir).
        println!("Renderizando el Word con WordCraft...");
        let wc = buscar_wordcraft()?;
        let pdf_word = tmp.join("word.pdf");
        let salida = ejecutar(
            wc.to_string_lossy().as_ref(),
            &[
                "convert",
                docx.to_string_lossy().as_ref(),
                pdf_word.to_string_lossy().as_ref(),
            ],
        )?;
        if !salida.status.success() {
            return Err(format!(
                "WordCraft no pudo convertir {}: {}",
                docx.display(),
                String::from_utf8_lossy(&salida.stderr)
            ));
        }
        if !pdf_word.exists() {
            return Err("WordCraft no dejó el PDF del Word".to_string());
        }

        // 2) Conteo de páginas y repaginación.
        let n_pdf = paginas_pdf(pdf_original)?;
        let n_docx = paginas_pdf(&pdf_word)?;
        informe.push_str(&format!(
            "VERA con ojos — {} frente a {}\nPDF original: {} páginas; Word renderizado: {} páginas (resolución {} ppp)\n\n",
            pdf_original.display(),
            docx.display(),
            n_pdf,
            n_docx,
            dpi
        ));
        if let Some(d) = desajuste_repaginacion(n_pdf, n_docx) {
            desajustes.push(d);
        }

        // 3) Páginas a muestrear.
        let muestra: Vec<u32> = match buscar_flag(args, "--paginas") {
            Some(lista) => lista
                .split(',')
                .filter_map(|v| v.trim().parse::<u32>().ok())
                .filter(|&p| p >= 1)
                .collect(),
            None => paginas_por_defecto(n_pdf),
        };
        if muestra.is_empty() {
            return Err("no hay páginas que muestrear (--paginas vacío)".to_string());
        }
        informe.push_str(&format!("Páginas muestreadas: {}\n\n", {
            let mut v: Vec<String> = muestra.iter().map(|p| p.to_string()).collect();
            v.sort_by_key(|s| s.parse::<u32>().unwrap_or(0));
            v.join(", ")
        }));

        // 4) Renglones por página (pdftotext sobre los dos renders).
        println!("Contando renglones con pdftotext...");
        let lineas_pdf = lineas_por_pagina(pdf_original)?;
        let lineas_docx = lineas_por_pagina(&pdf_word)?;
        if let Some(d) = comparar_lineas(&lineas_pdf, &lineas_docx) {
            desajustes.push(d);
        }
        let total_pdf: usize = lineas_pdf.iter().sum();
        let total_docx: usize = lineas_docx.iter().sum();
        // Exceso de renglones por pdftotext (fracción): confirma (o
        // desmiente) el detector de pasos cortos de renglones
        // partidos (ver `comparar_renglones_muestreados`).
        let exceso_lineas = if total_pdf > 0 {
            total_docx as f32 / total_pdf as f32 - 1.0
        } else {
            0.0
        };
        informe.push_str(&format!(
            "Renglones de texto (pdftotext): {} en el PDF, {} en el Word ({:+.1}%)\n\n",
            total_pdf,
            total_docx,
            if total_pdf > 0 {
                (total_docx as f32 - total_pdf as f32) / total_pdf as f32 * 100.0
            } else {
                0.0
            }
        ));

        // 5) Análisis por página muestreada.
        if let Some(dir) = &dir_overlay {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("no se pudo crear {}: {}", dir.display(), e))?;
        }
        println!("Analizando {} página(s) por píxeles...", muestra.len());
        let mut medidas_pdf: Vec<MedidaRenglones> = Vec::new();
        let mut medidas_docx: Vec<MedidaRenglones> = Vec::new();
        for &p in &muestra {
            if p > n_pdf {
                continue;
            }
            let p_docx = p.min(n_docx);
            let (img_pdf, png_pdf) = render_pagina(pdf_original, p, dpi, tmp)?;
            let (mut img_docx, png_docx) = render_pagina(&pdf_word, p_docx, dpi, tmp)?;
            if let Some(dir) = &dir_mantener {
                std::fs::create_dir_all(dir)
                    .map_err(|e| format!("no se pudo crear {}: {}", dir.display(), e))?;
                let _ = std::fs::write(dir.join(format!("pdf-p{:03}.png", p)), &png_pdf);
                let _ = std::fs::write(dir.join(format!("docx-p{:03}.png", p_docx)), &png_docx);
            }
            let mut reescalado = false;
            // Tamaño del render del Word ANTES de reescalarlo: la
            // rejilla de p. 1 lo necesita para saber si las dos
            // páginas son la misma (v0.49).
            let tamano_docx_original = (img_docx.ancho, img_docx.alto);
            if img_pdf.ancho != img_docx.ancho || img_pdf.alto != img_docx.alto {
                // Tamaño de página distinto en el Word: se iguala
                // reescalando el render del Word y se anota.
                img_docx = img_docx.reescalar_a(img_pdf.ancho, img_pdf.alto);
                reescalado = true;
            }
            if reescalado {
                notas.push(format!(
                    "página {}: el render del Word se reescaló a {}×{} para comparar (el tamaño de página difiere)",
                    p, img_pdf.ancho, img_pdf.alto
                ));
            }
            // Renglones de la página muestreada (pdftotext): la
            // evidencia por página del detector global de líneas.
            let l_pdf = lineas_pdf.get((p - 1) as usize).copied().unwrap_or(0);
            let l_docx = lineas_docx.get((p_docx - 1) as usize).copied().unwrap_or(0);
            informe.push_str(&format!(
                "Página {}: {} renglones en el PDF, {} en el Word (página {} del render)\n",
                p, l_pdf, l_docx, p_docx
            ));
            // Medidas de la zona superior por página (v0.46): el
            // gris y la tinta por separado — un fondo desplazado
            // difiere en gris pero no en tinta.
            informe.push_str(&format!(
                "Página {}: zona superior difiere {:.1}% en gris y {:.1}% en tinta (negro nuevo {:.1}%, sólido {:.1}%, tinta nueva {:.1}%)\n",
                p,
                diferencia_zona_superior(&img_pdf, &img_docx) * 100.0,
                diferencia_tinta_zona_superior(&img_pdf, &img_docx) * 100.0,
                fraccion_negro_nuevo(&img_pdf, &img_docx) * 100.0,
                fraccion_negro_nuevo_solido(&img_pdf, &img_docx) * 100.0,
                fraccion_tinta_nueva(&img_pdf, &img_docx) * 100.0
            ));
            // Detectores de banda y de zona superior (no necesitan
            // alinear contenido entre páginas).
            desajustes.extend(analizar_pagina(&img_pdf, &img_docx, p, dpi as f32));
            // Renglones partidos: se miden por página y se agregan
            // al final (una página suelta puede tener pocas filas).
            let m_pdf = medir_renglones(&img_pdf);
            let m_docx = medir_renglones(&img_docx);
            informe.push_str(&format!(
                "Página {}: {} renglones ({} partidos) en el PDF, {} renglones ({} partidos) en el Word\n",
                p, m_pdf.bandas, m_pdf.dobles, m_docx.bandas, m_docx.dobles
            ));
            medidas_pdf.push(m_pdf);
            medidas_docx.push(m_docx);
            // Comparación por zonas solo en la página 1: es la única
            // en la que el índice alinea el mismo contenido cuando
            // el Word repagina.
            if p == 1 {
                let (zonas, dy) = analizar_zonas_pagina1(
                    &img_pdf,
                    &img_docx,
                    ZONAS_FILAS,
                    ZONAS_COLS,
                    dpi as f32,
                    tamano_docx_original,
                );
                informe.push_str(&format!(
                    "Página 1: desplazamiento vertical global {:+} px ({:+.0} pt a {} ppp)\n",
                    dy,
                    dy as f32 * 72.0 / dpi as f32,
                    dpi
                ));
                desajustes.extend(zonas);
            }
            // Overlay rojo/azul de la página muestreada.
            if let Some(dir) = &dir_overlay {
                if let Ok(png) = overlay_rojo_azul(&img_pdf, &img_docx) {
                    let ruta = dir.join(format!("overlay-p{:03}.png", p));
                    if std::fs::write(&ruta, &png).is_ok() {
                        notas.push(format!("overlay de la página {}: {}", p, ruta.display()));
                    }
                }
            }
        }
        // Renglones partidos, agregados sobre la muestra. El
        // detector de pasos cortos solo avisa si pdftotext confirma
        // el exceso de renglones (ver `comparar_renglones_muestreados`).
        if let Some(d) =
            comparar_renglones_muestreados(&medidas_pdf, &medidas_docx, exceso_lineas)
        {
            desajustes.push(d);
        }
        Ok(())
    })();

    // Informe final. Solo se escribe si el análisis terminó bien:
    // si hubo un error (p. ej. WordCraft no convirtió), el
    // informe parcial diría «Sin desajustes» y mentiría.
    match &resultado {
        Ok(()) => {
            if !notas.is_empty() {
                informe.push_str("Notas:\n");
                for n in &notas {
                    informe.push_str(&format!("- {}\n", n));
                }
                informe.push('\n');
            }
            if desajustes.is_empty() {
                informe.push_str("Sin desajustes visuales en las páginas muestreadas.\n");
            } else {
                // Orden: globales primero, luego por página y tipo.
                let mut ordenados = desajustes.clone();
                ordenados.sort_by_key(|d| (d.pagina, d.tipo.nombre().to_string()));
                informe.push_str(&format!("DESAJUSTES: {}\n\n", ordenados.len()));
                for d in &ordenados {
                    let pag = if d.pagina == 0 {
                        "global".to_string()
                    } else {
                        format!("página {}", d.pagina)
                    };
                    informe.push_str(&format!(
                        "- [{}] {} — {}: {}\n",
                        pag,
                        d.tipo.nombre(),
                        d.region,
                        d.detalle
                    ));
                }
            }
            print!("{}", informe);
            if let Some(ruta) = &salida_informe {
                let mut f = std::fs::File::create(ruta)
                    .map_err(|e| format!("no se pudo escribir {}: {}", ruta.display(), e))?;
                f.write_all(informe.as_bytes())
                    .map_err(|e| format!("no se pudo escribir {}: {}", ruta.display(), e))?;
                println!("\nInforme guardado en {}", ruta.display());
            }
        }
        Err(_) => {}
    }
    // Limpieza del temporal.
    let _ = std::fs::remove_dir_all(&base_tmp);
    resultado?;
    exit(if desajustes.is_empty() { 0 } else { 2 });
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn r26_wordcraft_cli_por_variable_de_entorno() {
        // (v0.61, R26; sin ruta fija desde v0.95) $WORDCRAFT_CLI
        // manda cuando existe. Se prueba con un archivo que existe
        // en cualquier máquina (el propio binario de pruebas), no
        // con la ruta de instalación de un workspace concreto.
        let real = std::env::current_exe().expect("binario de pruebas");
        let r = resolver_wordcraft(Some(real.to_string_lossy().into_owned()));
        assert!(r.is_ok(), "la ruta existente resuelve: {:?}", r);
        assert_eq!(r.unwrap(), real);
        // Y una ruta que no existe da error claro, no un fallo
        // silencioso en el render.
        let r2 = resolver_wordcraft(Some("/no/existe/wordcraft-cli".to_string()));
        assert!(r2.is_err(), "ruta inexistente da error: {:?}", r2);
    }

    #[test]
    fn r26_wordcraft_cli_por_instalacion_conocida() {
        // (v0.61, R26; v0.95) Sin variable, resuelve por la
        // instalación conocida del workspace (o por el PATH). Si
        // WordCraft no está instalado en esta máquina, la prueba
        // se salta: su ausencia es un error declarado del
        // resolvedor, no un fallo de la suite.
        let Ok(p) = resolver_wordcraft(None) else {
            return;
        };
        assert!(
            p.to_string_lossy().ends_with("wordcraft-cli"),
            "es el CLI: {}",
            p.display()
        );
    }
}
