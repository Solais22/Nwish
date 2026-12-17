//! Herramienta de prueba de Nwish.
//! Uso:
//!   nwish entrada.docx salida.pdf [--fuentes DIR] [--log archivo.log]
//!   nwish pdf-a-word entrada.pdf salida.docx [--modo fiel|limpio] [--password <contraseña>] [--log archivo.log] [--vera-ojos] [--sin-verificar-render]
//!   nwish verificar-render original.pdf convertido.docx
//!
//! Con `--verificar-render` (v0.74, R63), tras convertir, el
//! borrador se renderiza con el renderizador de prueba (WordCraft
//! CLI, declarado como tal) y el reporte cuenta las desviaciones
//! visibles. El subcomando `verificar-render` mide cualquier
//! .docx ya convertido contra su PDF original (salida 2 si hay
//! desviaciones visibles, 1 si no se pudo medir).
//!
//! Con `--vera-ojos` (v0.46), tras convertir, ejecuta la
//! verificación visual VERA con ojos (el binario `vera-ojos` junto
//! a este ejecutable) sobre el PDF y el Word, y añade su resultado
//! al final; si encuentra desajustes visuales, la salida es 2
//! aunque la conversión no tuviera avisos. Sin el flag, la
//! conversión imprime el comando exacto para correrla a mano: la
//! verificación visual tarda minutos en documentos grandes
//! (LibreOffice) y no debe ralentizar la conversión normal.
//!
//! Códigos de salida (v0.34, PDF a Word):
//!   0 = conversión completada sin avisos
//!   1 = PDF corrupto o no convertible (o error al leer/escribir
//!       archivos); incluye E006: cifrado sin contraseña o con
//!       contraseña incorrecta (v0.89: no se crea ni se sobrescribe
//!       el .docx destino; antes salía un Word vacío con 2)
//!   2 = conversión completada con avisos (revisa el reporte)
//!   3 = uso incorrecto (faltan argumentos)
//! Antes de la v0.34 el uso incorrecto salía con 2 y cualquier
//! conversión con avisos salía con 0: los scripts que miren el código
//! de salida deben actualizarse (el corredor del corpus ya acepta
//! el 2 como "con avisos"). Word a PDF sigue en 0/1.

use nwish::config::ModoSalida;
use nwish::fuentes::Fuentes;
use nwish::registro_logs::{iniciar_log, log_error, log_info, ErrorNwish};
use std::path::PathBuf;
use std::process::exit;

/// Busca `--flag valor` en los argumentos y devuelve el valor.
fn buscar_flag(args: &[String], flag: &str) -> Option<PathBuf> {
    let mut i = 1;
    while i + 1 < args.len() {
        if args[i] == flag {
            return Some(PathBuf::from(&args[i + 1]));
        }
        i += 1;
    }
    None
}

/// Modo de salida desde su nombre en la CLI (v0.43): `fiel` (o
/// `fiel-al-pdf`) es el modo de siempre; `limpio` (o
/// `editable-limpio`) es el documento editable. Cualquier otro valor
/// es uso incorrecto.
fn parse_modo(s: &str) -> Result<ModoSalida, ()> {
    match s {
        "fiel" | "fiel-al-pdf" => Ok(ModoSalida::Fiel),
        "limpio" | "editable-limpio" => Ok(ModoSalida::Limpio),
        _ => Err(()),
    }
}

/// Reordena argv para que los flags (--log, --fuentes, --password,
/// --modo, --vera-ojos) puedan ir en cualquier posición (v0.34): devuelve
/// [programa] + posicionales + flags.
/// Sin esto, `--log` antes del subcomando rompía el despacho: args[1] era
/// "--log" y el CLI trataba ese flag como archivo de entrada ("No such file").
fn normalizar_args(args: &[String]) -> Vec<String> {
    let mut posicionales: Vec<String> = Vec::new();
    let mut flags: Vec<String> = Vec::new();
    let mut i = 1;
    while i < args.len() {
        if (args[i] == "--log"
            || args[i] == "--fuentes"
            || args[i] == "--password"
            || args[i] == "--modo")
            && i + 1 < args.len()
        {
            flags.push(args[i].clone());
            flags.push(args[i + 1].clone());
            i += 2;
        } else if args[i] == "--log"
            || args[i] == "--fuentes"
            || args[i] == "--password"
            || args[i] == "--modo"
            || args[i] == "--vera-ojos"
            || args[i] == "--verificar-render"
        {
            // Flag sin valor: se conserva al final; los bucles lo ignoran.
            flags.push(args[i].clone());
            i += 1;
        } else {
            posicionales.push(args[i].clone());
            i += 1;
        }
    }
    let mut salida = vec![args[0].clone()];
    salida.extend(posicionales);
    salida.extend(flags);
    salida
}

/// Localiza el binario `vera-ojos` junto a este ejecutable (o en el
/// PATH si no está ahí) y lo corre sobre el PDF original y el Word
/// convertido, imprimiendo su informe. Devuelve su código de salida
/// (0 sin desajustes, 2 con desajustes) o un error si no se pudo
/// ejecutar (entonces la conversión sigue valiendo: la verificación
/// visual es un chequeo aparte, no parte de la conversión).
fn ejecutar_vera_ojos(pdf: &PathBuf, docx: &PathBuf) -> Result<i32, String> {
    let junto_a_nwish = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("vera-ojos")));
    let programa = match &junto_a_nwish {
        Some(p) if p.exists() => p.clone(),
        _ => PathBuf::from("vera-ojos"),
    };
    println!("Ejecutando VERA con ojos (render con LibreOffice; en documentos grandes tarda unos minutos)...");
    let salida = std::process::Command::new(&programa)
        .arg(pdf)
        .arg(docx)
        .output()
        .map_err(|e| format!("no se pudo ejecutar `{}`: {}", programa.display(), e))?;
    print!("{}", String::from_utf8_lossy(&salida.stdout));
    eprint!("{}", String::from_utf8_lossy(&salida.stderr));
    Ok(salida.status.code().unwrap_or(1))
}

/// Comando exacto para correr la verificación visual a mano.
fn comando_vera_ojos(pdf: &PathBuf, docx: &PathBuf) -> String {
    format!("vera-ojos {} {}", pdf.display(), docx.display())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let args = normalizar_args(&args);
    // --log puede ir en cualquier posición (v0.34): se busca antes
    // de despachar para que el log recoja toda la conversión.
    if let Some(ruta) = buscar_flag(&args, "--log") {
        if let Err(e) = iniciar_log(&ruta) {
            eprintln!("Aviso: {}", e);
            eprintln!("El log seguirá solo por stderr.");
        }
    }
    if args.len() >= 2 && args[1] == "pdf-a-word" {
        pdf_a_word(&args);
        return;
    }
    if args.len() >= 2 && args[1] == "verificar-render" {
        verificar_render_cli(&args);
        return;
    }
    if args.len() < 3 {
        eprintln!("Uso: nwish entrada.docx salida.pdf [--fuentes DIR] [--log archivo.log]");
        eprintln!("     nwish pdf-a-word entrada.pdf salida.docx [--modo fiel|limpio] [--password <contraseña>] [--log archivo.log] [--vera-ojos] [--sin-verificar-render]");
        eprintln!("     nwish verificar-render original.pdf convertido.docx");
        exit(3);
    }
    let entrada = PathBuf::from(&args[1]);
    let salida = PathBuf::from(&args[2]);
    let mut dir_fuentes = PathBuf::from("/usr/share/fonts/truetype/liberation");
    let mut i = 3;
    while i < args.len() {
        if args[i] == "--fuentes" && i + 1 < args.len() {
            dir_fuentes = PathBuf::from(&args[i + 1]);
            i += 2;
        } else if args[i] == "--log" {
            i += 2; // ya se abrió en main()
        } else {
            i += 1;
        }
    }
    let fuentes = match Fuentes::cargar(&dir_fuentes) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("No pude cargar las fuentes: {}", e);
            exit(1);
        }
    };
    match nwish::convertir_archivo(&entrada, &salida, &fuentes) {
        Ok((n, avisos)) => {
            println!("OK: {} página(s) -> {}", n, salida.display());
            for a in &avisos {
                eprintln!("Aviso: {}", a);
            }
        }
        Err(e) => {
            eprintln!("Error: {}", e);
            exit(1);
        }
    }
}

/// Subcomando `verificar-render` (v0.74, R63): mide un .docx ya
/// convertido contra su PDF original renderizándolo con el
/// renderizador de prueba. Salida 0 sin desviaciones visibles,
/// 2 con desviaciones, 1 si no se pudo medir, 3 uso incorrecto.
fn verificar_render_cli(args: &[String]) {
    if args.len() < 4 {
        eprintln!("Uso: nwish verificar-render original.pdf convertido.docx");
        exit(3);
    }
    let pdf = match std::fs::read(&args[2]) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("No pude leer {}: {}", args[2], e);
            exit(1);
        }
    };
    let docx = match std::fs::read(&args[3]) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("No pude leer {}: {}", args[3], e);
            exit(1);
        }
    };
    let config = nwish::config::Config::default();
    match nwish::verificacion_render::verificar_render(&pdf, &docx, &config) {
        Ok(m) => {
            println!("{}", m.como_texto());
            for d in &m.detalle {
                println!("  pág. render: {}", d);
            }
            exit(if m.desviaciones() > 0 { 2 } else { 0 });
        }
        Err(e) => {
            eprintln!("Verificación renderizada: no medida ({})", e);
            exit(1);
        }
    }
}

fn pdf_a_word(args: &[String]) {
    if args.len() < 4 {
        eprintln!("Uso: nwish pdf-a-word entrada.pdf salida.docx [--modo fiel|limpio] [--password <contraseña>] [--log archivo.log] [--vera-ojos] [--sin-verificar-render]");
        exit(3);
    }
    let entrada = PathBuf::from(&args[2]);
    let salida = PathBuf::from(&args[3]);
    let mut contrasena: Option<String> = None;
    let mut modo = ModoSalida::Fiel;
    let mut vera_ojos = false;
    // (v0.76, R79) La verificación renderizada corre POR DEFECTO
    // en el CLI: qué pasa — decía «Sin errores» sin haber
    // renderizado; por qué importa — los defectos de cápsula
    // vacía solo se ven en el render. Sin renderizador, el
    // reporte declara la métrica no medida (nunca inventada).
    // --sin-verificar-render la apaga.
    let mut verificar_render = true;
    let mut i = 4;
    while i < args.len() {
        if args[i] == "--password" && i + 1 < args.len() {
            contrasena = Some(args[i + 1].clone());
            i += 2;
        } else if args[i] == "--vera-ojos" {
            vera_ojos = true;
            i += 1;
        } else if args[i] == "--verificar-render" {
            verificar_render = true;
            i += 1;
        } else if args[i] == "--sin-verificar-render" {
            verificar_render = false;
            i += 1;
        } else if args[i] == "--modo" && i + 1 < args.len() {
            match parse_modo(&args[i + 1]) {
                Ok(m) => modo = m,
                Err(()) => {
                    eprintln!(
                        "Uso: --modo admite fiel (o fiel-al-pdf) o limpio (o editable-limpio), no '{}'",
                        args[i + 1]
                    );
                    exit(3);
                }
            }
            i += 2;
        } else if args[i] == "--log" {
            i += 2; // ya se abrió en main()
        } else {
            i += 1;
        }
    }
    let mut config = nwish::config::Config::default();
    config.modo = modo;
    config.verificar_render = verificar_render;
    log_info(
        None,
        "CLI",
        &format!(
            "conversión PDF a Word: {} -> {}",
            entrada.display(),
            salida.display()
        ),
    );
    match nwish::pdf_a_word::convertir_pdf_a_word_archivo_con_config(
        &entrada,
        &salida,
        contrasena.as_deref(),
        config,
    ) {
        Ok(reporte) => {
            println!("OK: {} -> {}", entrada.display(), salida.display());
            println!("{}", reporte.como_texto());
            if let Some(ruta) = buscar_flag(args, "--log") {
                println!("Log guardado en {}", ruta.display());
            }
            // Verificación visual (v0.46): opcional y AL FINAL, para
            // no ralentizar ni cambiar la conversión normal. Con
            // --vera-ojos se ejecuta y su resultado manda en la
            // salida (2 si hay desajustes visuales); sin el flag
            // solo se imprime el comando exacto para correrla a
            // mano. Si vera-ojos no se puede ejecutar, la
            // conversión sigue valiendo con su propio código.
            let mut desajustes_visuales = false;
            if vera_ojos {
                match ejecutar_vera_ojos(&entrada, &salida) {
                    Ok(0) => println!("VERA con ojos: sin desajustes visuales."),
                    Ok(2) => {
                        println!("VERA con ojos: hay desajustes visuales (ver el informe de arriba).");
                        desajustes_visuales = true;
                    }
                    Ok(_) | Err(_) => {
                        println!(
                            "VERA con ojos no se pudo ejecutar: para comparar el render del Word con el PDF original, corre: {}",
                            comando_vera_ojos(&entrada, &salida)
                        );
                    }
                }
            } else {
                println!(
                    "Verificación visual no ejecutada: para comparar el render del Word con el PDF original, corre: {}",
                    comando_vera_ojos(&entrada, &salida)
                );
            }
            if reporte.avisos.is_empty() && !desajustes_visuales {
                println!("Conversión completada");
                exit(0);
            } else if desajustes_visuales {
                println!(
                    "Conversión completada con desajustes visuales: revisa el informe de VERA con ojos",
                );
                exit(2);
            } else {
                println!(
                    "Conversión completada con avisos ({}): revisa el reporte y el log",
                    reporte.avisos.len()
                );
                exit(2);
            }
        }
        Err(e) => {
            // El error ya viene clasificado y registrado en el log
            // desde el punto donde falló; aquí solo se muestra el
            // resumen final con su código. Si el error no es un
            // ErrorNwish (p. ej. falló antes de entrar al motor),
            // se clasifica y se registra aquí para que no se pierda.
            let en = ErrorNwish::de_error(e.as_ref());
            if e.downcast_ref::<ErrorNwish>().is_none() {
                log_error(
                    Some(en.codigo),
                    "CLI",
                    &format!("{}: {}", en.codigo.titulo(), en.detalle),
                );
            }
            if en.codigo == nwish::registro_logs::CodigoError::CifradoSinContrasena {
                eprintln!("No se convirtió: {}", en);
            } else {
                eprintln!("PDF corrupto: {}", en);
            }
            exit(1);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn v(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn log_antes_del_subcomando() {
        assert_eq!(
            normalizar_args(&v(&["nwish", "--log", "f.log", "pdf-a-word", "in.pdf", "out.docx"])),
            v(&["nwish", "pdf-a-word", "in.pdf", "out.docx", "--log", "f.log"])
        );
    }

    #[test]
    fn log_despues_de_los_archivos_no_cambia() {
        assert_eq!(
            normalizar_args(&v(&["nwish", "pdf-a-word", "in.pdf", "out.docx", "--log", "f.log"])),
            v(&["nwish", "pdf-a-word", "in.pdf", "out.docx", "--log", "f.log"])
        );
    }

    #[test]
    fn fuentes_antes_de_los_archivos() {
        assert_eq!(
            normalizar_args(&v(&["nwish", "--fuentes", "/tmp/f", "in.docx", "out.pdf"])),
            v(&["nwish", "in.docx", "out.pdf", "--fuentes", "/tmp/f"])
        );
    }

    #[test]
    fn sin_flags_no_cambia() {
        assert_eq!(
            normalizar_args(&v(&["nwish", "pdf-a-word", "in.pdf", "out.docx"])),
            v(&["nwish", "pdf-a-word", "in.pdf", "out.docx"])
        );
    }

    #[test]
    fn modo_antes_del_subcomando() {
        assert_eq!(
            normalizar_args(&v(&[
                "nwish", "--modo", "limpio", "pdf-a-word", "in.pdf", "out.docx"
            ])),
            v(&["nwish", "pdf-a-word", "in.pdf", "out.docx", "--modo", "limpio"])
        );
    }

    #[test]
    fn modo_despues_de_los_archivos_no_cambia() {
        assert_eq!(
            normalizar_args(&v(&[
                "nwish", "pdf-a-word", "in.pdf", "out.docx", "--modo", "limpio"
            ])),
            v(&["nwish", "pdf-a-word", "in.pdf", "out.docx", "--modo", "limpio"])
        );
    }

    #[test]
    fn vera_ojos_antes_del_subcomando() {
        assert_eq!(
            normalizar_args(&v(&[
                "nwish", "--vera-ojos", "pdf-a-word", "in.pdf", "out.docx"
            ])),
            v(&["nwish", "pdf-a-word", "in.pdf", "out.docx", "--vera-ojos"])
        );
    }

    #[test]
    fn vera_ojos_despues_de_los_archivos_no_cambia() {
        assert_eq!(
            normalizar_args(&v(&[
                "nwish", "pdf-a-word", "in.pdf", "out.docx", "--vera-ojos"
            ])),
            v(&["nwish", "pdf-a-word", "in.pdf", "out.docx", "--vera-ojos"])
        );
    }

    #[test]
    fn verificar_render_antes_del_subcomando() {
        assert_eq!(
            normalizar_args(&v(&[
                "nwish", "--verificar-render", "pdf-a-word", "in.pdf", "out.docx"
            ])),
            v(&["nwish", "pdf-a-word", "in.pdf", "out.docx", "--verificar-render"])
        );
    }

    #[test]
    fn comando_vera_ojos_usa_las_rutas_de_la_conversion() {
        assert_eq!(
            comando_vera_ojos(&PathBuf::from("a.pdf"), &PathBuf::from("b.docx")),
            "vera-ojos a.pdf b.docx"
        );
    }

    #[test]
    fn parse_modo_acepta_canonicos_y_alias() {
        assert_eq!(parse_modo("fiel"), Ok(ModoSalida::Fiel));
        assert_eq!(parse_modo("fiel-al-pdf"), Ok(ModoSalida::Fiel));
        assert_eq!(parse_modo("limpio"), Ok(ModoSalida::Limpio));
        assert_eq!(parse_modo("editable-limpio"), Ok(ModoSalida::Limpio));
    }

    #[test]
    fn parse_modo_rechaza_lo_demas() {
        assert_eq!(parse_modo("Fiel"), Err(()));
        assert_eq!(parse_modo(""), Err(()));
        assert_eq!(parse_modo("rapido"), Err(()));
    }
}
