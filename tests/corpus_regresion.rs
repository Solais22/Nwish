//! Corpus de regresión de la auditoría v0.86 (v0.96, punto 10,
//! primera mitad: corpus verde ANTES de partir funciones gigantes).
//!
//! Cada defecto confirmado en v0.87–v0.95 (R135–R150) queda fijado
//! por su PDF sintético original en `prueba/corpus-regresion/` más
//! la expectativa medida en la versión que lo corrigió (ver el
//! manifiesto `prueba/corpus-regresion/MANIFIESTO.md`). La prueba
//! convierte el fixture por la API pública y afirma sobre el
//! .docx (XML) y el reporte: si una regla se revierte, el corpus
//! falla aquí aunque la prueba unitaria de la regla se borre.
//!
//! Los casos que no caben como fixture (bomba de operadores de
//! 3.000.000 de Tj: ~18 s) van `#[ignore]` con su motivo; el resto
//! corre en la suite normal. Sin rutas fijas: los fixtures se
//! leen desde `CARGO_MANIFEST_DIR`.

use nwish::config::{Config, ModoSalida};
use nwish::pdf_a_word::{
    convertir_pdf_a_word_archivo_con_contrasena, convertir_pdf_a_word_con_config,
    ReporteConversion,
};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;

fn fixture(nombre: &str) -> Vec<u8> {
    let ruta = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("prueba/corpus-regresion")
        .join(nombre);
    std::fs::read(&ruta).unwrap_or_else(|e| panic!("fixture {}: {}", ruta.display(), e))
}

fn fixture_cifrado(nombre: &str) -> Vec<u8> {
    let ruta = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("prueba/fixtures-aes256")
        .join(nombre);
    std::fs::read(&ruta).unwrap_or_else(|e| panic!("fixture {}: {}", ruta.display(), e))
}

struct Salida {
    partes: HashMap<String, String>,
    reporte: ReporteConversion,
}

impl Salida {
    fn doc(&self) -> &str {
        self.partes
            .get("word/document.xml")
            .map(|s| s.as_str())
            .unwrap_or("")
    }
    fn parte(&self, nombre: &str) -> &str {
        self.partes.get(nombre).map(|s| s.as_str()).unwrap_or("")
    }
    fn cuenta(&self, aguja: &str) -> usize {
        self.doc().matches(aguja).count()
    }
}

fn convertir(bytes: &[u8], modo: ModoSalida) -> Salida {
    convertir_clave(bytes, modo, None).expect("la conversión del corpus debe abrir")
}

fn convertir_clave(
    bytes: &[u8],
    modo: ModoSalida,
    clave: Option<&str>,
) -> Result<Salida, Box<dyn std::error::Error>> {
    let config = Config {
        modo,
        ..Config::default()
    };
    let (docx, reporte) = convertir_pdf_a_word_con_config(bytes, clave, config)?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("docx zip válido");
    let mut partes = HashMap::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).expect("entrada zip");
        let nombre = f.name().to_string();
        let mut buf = Vec::new();
        let _ = f.read_to_end(&mut buf);
        partes.insert(nombre, String::from_utf8_lossy(&buf).into_owned());
    }
    Ok(Salida { partes, reporte })
}

fn ambos(nombre: &str) -> (Salida, Salida) {
    let b = fixture(nombre);
    (
        convertir(&b, ModoSalida::Fiel),
        convertir(&b, ModoSalida::Limpio),
    )
}

// R135 (v0.87): /Artifact Header/Footer se conserva y se levanta a
// header/footer reales; el resto se descarta CONTADO y la nota no
// puede ser 100% sobre lo mutilado. Antes: desaparecía en silencio.
#[test]
fn corpus_r135_artefactos_header_footer_y_conteo() {
    for s in [ambos("v087-artefactos.pdf").0, ambos("v087-artefactos.pdf").1] {
        assert!(
            s.parte("word/header1.xml")
                .contains("Encabezado del documento de prueba"),
            "header real con el texto marcado /Artifact Header"
        );
        assert!(s.parte("word/footer1.xml").contains("Pie del documento"));
        assert!(
            !s.doc().contains("Tras el span sigue artefacto"),
            "sin fuga por desbalance EMC"
        );
        let a = &s.reporte.artefactos;
        assert!(a.conservados_encabezado >= 3, "conservados: {:?}", a);
        assert!(a.conservados_pie >= 3, "conservados pie: {:?}", a);
        assert_eq!(a.descartados_paginacion_fragmentos, 3);
        assert_eq!(a.descartados_marca_agua_fragmentos, 3);
        assert!(a.descartados_disposicion_palabras > 0);
        assert!(
            s.reporte.visual_media <= 99.9,
            "nunca 100% con descarte: {}",
            s.reporte.visual_media
        );
    }
}

// R136 (v0.88): en limpio, al quitar la banda/fondo el texto claro
// se oscurece; nada blanco invisible sobre blanco. Fiel conserva.
#[test]
fn corpus_r136_contraste_tras_quitar_fondos() {
    let (fiel, limpio) = ambos("v088-contraste.pdf");
    assert!(fiel.cuenta("FFFFFF") >= 1, "fiel conserva blanco sobre banda");
    assert_eq!(
        limpio.cuenta("FFFFFF"),
        0,
        "limpio sin blanco invisible: {}",
        limpio.doc()
    );
    assert_eq!(limpio.cuenta("D9D9D9"), 0, "gris claro huérfano oscurecido");
    assert!(limpio.doc().contains("Titulo blanco sobre banda azul"));
    assert!(limpio.reporte.texto_claro_oscurecido >= 5);
}

// R137 (v0.89): cifrado sin clave = error E006, sin .docx y sin
// adivinar claves («test»); con clave (usuario o propietario) abre;
// el destino previo queda intacto.
#[test]
fn corpus_r137_cifrado_e006_sin_adivinar() {
    for (bytes, clave_ok) in [
        (fixture_cifrado("aes256-usuario-propietario.pdf"), "usuario44"),
        (fixture_cifrado("aes256-solo-usuario.pdf"), "usuario44"),
        (fixture_cifrado("rc4-test.pdf"), "test"),
        (fixture("v089-rc4-clave.pdf"), "clave89"),
    ] {
        let err = convertir_clave(&bytes, ModoSalida::Fiel, None)
            .err()
            .expect("sin clave debe fallar, no entregar Word vacío");
        assert!(err.to_string().contains("E006"), "error: {}", err);
        let err = convertir_clave(&bytes, ModoSalida::Fiel, Some("incorrecta"))
            .err()
            .expect("clave incorrecta debe fallar");
        assert!(err.to_string().contains("E006"), "error: {}", err);
        convertir_clave(&bytes, ModoSalida::Fiel, Some(clave_ok))
            .expect("con la clave de usuario abre");
    }
    // Propietario también abre (RC4 incluido, hallazgo lateral v0.89).
    convertir_clave(
        &fixture("v089-rc4-clave.pdf"),
        ModoSalida::Fiel,
        Some("propietario89"),
    )
    .expect("propietario RC4 abre");
    convertir_clave(
        &fixture_cifrado("aes256-usuario-propietario.pdf"),
        ModoSalida::Fiel,
        Some("propietario44"),
    )
    .expect("propietario AES abre");
    // Solo-propietario (usuario vacío) abre sin clave: es legítimo.
    convertir_clave(
        &fixture_cifrado("aes256-solo-propietario.pdf"),
        ModoSalida::Fiel,
        None,
    )
    .expect("usuario vacío abre sin clave");
    // Destino previo intacto byte a byte ante E006.
    let dir = std::env::temp_dir().join(format!("nwish-corpus-r137-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let entrada = dir.join("cifrado.pdf");
    let destino = dir.join("salida.docx");
    std::fs::write(&entrada, fixture_cifrado("rc4-test.pdf")).unwrap();
    std::fs::write(&destino, b"contenido previo").unwrap();
    let r = convertir_pdf_a_word_archivo_con_contrasena(&entrada, &destino, None);
    assert!(r.is_err());
    assert_eq!(std::fs::read(&destino).unwrap(), b"contenido previo");
    let _ = std::fs::remove_dir_all(&dir);
}

// R138/R139 (v0.90): glifo de respaldo entrelazado en su sitio y
// bidi intra-fragmento con w:rtl/w:bidi. Antes: saltillo al final
// de la línea y árabe visual al revés.
#[test]
fn corpus_r138_r139_saltillo_y_bidi() {
    for s in [ambos("v090-saltillo.pdf").0, ambos("v090-saltillo.pdf").1] {
        let doc = s.doc();
        let pos = |a: &str| doc.find(a).unwrap_or_else(|| panic!("falta {}", a));
        assert!(
            pos("Guirá") < pos("laatu") && pos("didxazá") < pos("bidxaa"),
            "orden de la línea conservado"
        );
        // El saltillo va dentro de la palabra, no al final: entre
        // «Guirá» y «laatu» hay un ʼ, y tras «na» otro antes de «a».
        let entre = &doc[pos("Guirá")..pos("laatu")];
        assert!(entre.contains('ʼ'), "saltillo entrelazado: {}", entre);
    }
    for s in [ambos("v090-arabe.pdf").0, ambos("v090-arabe.pdf").1] {
        let doc = s.doc();
        assert!(doc.contains("السلام عليكم"), "árabe en orden lógico");
        assert!(doc.contains("שלום עולם"), "hebreo en orden lógico");
        assert!(s.cuenta("w:rtl") >= 1 && s.cuenta("w:bidi") >= 1);
        assert!(doc.contains("Control latino intacto"));
    }
}

// R140 (v0.91): denominador independiente; truncado/flujo roto no
// dan 100%, blanco legítima sí, sin %%EOF se topa en 99,9.
#[test]
fn corpus_r140_denominador_independiente() {
    let completo = convertir(&fixture("v091-completo.pdf"), ModoSalida::Fiel);
    assert!((completo.reporte.visual_media - 100.0).abs() < 0.05);
    assert!(completo.reporte.censo_paginas_perdidas.is_empty());

    let truncado = convertir(&fixture("v091-truncado.pdf"), ModoSalida::Fiel);
    assert_eq!(truncado.reporte.censo_paginas_declaradas, 3);
    assert_eq!(truncado.reporte.censo_paginas_perdidas, vec![2, 3]);
    assert!(
        truncado.reporte.visual_media < 40.0,
        "truncado no da 100: {}",
        truncado.reporte.visual_media
    );

    let blanco = convertir(&fixture("v091-blanco.pdf"), ModoSalida::Fiel);
    assert!(blanco.reporte.censo_paginas_perdidas.is_empty());
    assert!((blanco.reporte.visual_media - 100.0).abs() < 0.05);

    let sin_eof = convertir(&fixture("v091-sin-eof.pdf"), ModoSalida::Fiel);
    assert!(!sin_eof.reporte.censo_eof_presente);
    assert!(sin_eof.reporte.visual_media <= 99.9);

    let roto = convertir(&fixture("v091-flujo-roto.pdf"), ModoSalida::Fiel);
    assert_eq!(roto.reporte.censo_paginas_perdidas, vec![2]);
    assert!(roto.reporte.visual_media < 70.0);
}

// R141–R143 (v0.92): bordes medidos (nada de BFBFBF fijo), vMerge
// de una línea con regla parcial, gridSpan desde bordes dibujados.
#[test]
fn corpus_r141_r143_tablas() {
    let bordes = convertir(&fixture("v092-bordes.pdf"), ModoSalida::Fiel);
    assert!(bordes.cuenta("0000FF") >= 1, "borde azul medido");
    assert_eq!(bordes.cuenta("BFBFBF"), 0, "sin gris fijo");
    let relleno = convertir(&fixture("v092-bordes-relleno.pdf"), ModoSalida::Fiel);
    assert!(relleno.cuenta("FF0000") >= 1, "borde rojo de rellenos");
    assert_eq!(relleno.cuenta("BFBFBF"), 0);

    let vm = convertir(&fixture("v092-vmerge.pdf"), ModoSalida::Fiel);
    assert_eq!(vm.cuenta("vMerge"), 2, "restart + continuación");
    let cerrada = convertir(&fixture("v092-vmerge-cerrada.pdf"), ModoSalida::Fiel);
    assert_eq!(cerrada.cuenta("vMerge"), 0, "control: regla completa no fusiona");

    for (nombre, span) in [
        ("v092-gridspan-centrado.pdf", "w:val=\"2\""),
        ("v092-gridspan-izquierda.pdf", "w:val=\"2\""),
        ("v092-gridspan-solo.pdf", "w:val=\"3\""),
    ] {
        let s = convertir(&fixture(nombre), ModoSalida::Fiel);
        assert_eq!(s.cuenta("gridSpan"), 1, "{}", nombre);
        assert!(s.doc().contains(span), "{} span {}", nombre, span);
        assert_eq!(s.reporte.tablas, 1, "{} dentro de la tabla", nombre);
    }
    let control = convertir(&fixture("v092-gridspan-control.pdf"), ModoSalida::Fiel);
    assert_eq!(control.cuenta("gridSpan"), 0, "centrados en su celda: sin span");
}

// R144 (v0.93): justificado sin última corta no es centrado.
#[test]
fn corpus_r144_justificado_no_centrado() {
    for nombre in [
        "v093-justificado-sin-ultima-corta.pdf",
        "v093-justificado-con-ultima-corta.pdf",
        "v093-justificado-dos-lineas.pdf",
    ] {
        for s in [ambos(nombre).0, ambos(nombre).1] {
            assert_eq!(s.cuenta("jc w:val=\"both\""), 1, "{}", nombre);
            assert_eq!(s.cuenta("jc w:val=\"center\""), 0, "{}", nombre);
        }
    }
    for nombre in ["v093-centrado-real.pdf", "v093-verso-centrado.pdf"] {
        let s = convertir(&fixture(nombre), ModoSalida::Fiel);
        assert!(s.cuenta("jc w:val=\"center\"") >= 1, "{}", nombre);
        assert_eq!(s.cuenta("jc w:val=\"both\""), 0, "{}", nombre);
    }
    let izq = convertir(&fixture("v093-izquierda.pdf"), ModoSalida::Fiel);
    assert_eq!(izq.cuenta("jc w:val=\"both\""), 0);
    assert_eq!(izq.cuenta("jc w:val=\"center\""), 0);
}

// R145–R149 (v0.94): radio redondeado, girado en cuerpo, hueco
// antes de forma en línea, línea de título sin duplicar en limpio,
// marcador de lista medido.
#[test]
fn corpus_r145_r149_formas_y_marcadores() {
    let red = convertir(&fixture("v094-redondeado.pdf"), ModoSalida::Fiel);
    assert!(red.cuenta("roundRect") >= 3, "redondeado normal y panel");
    assert!(red.doc().contains("val 15000"), "radio r12 conservado");
    assert!(red.doc().contains("val 16667"), "radio del panel");
    assert!(red.doc().contains("val 50000"), "estadio intacto");
    for nombre in ["v094-panel-solo.pdf", "v094-panel-vacio.pdf"] {
        let s = convertir(&fixture(nombre), ModoSalida::Fiel);
        assert!(s.cuenta("roundRect") >= 1, "{}", nombre);
    }

    let girado = convertir(&fixture("v094-girado-cuerpo.pdf"), ModoSalida::Fiel);
    assert_eq!(girado.cuenta("rot=\"16200000\""), 2, "dos girados en cuerpo");

    // Hueco grande entre piezas altas se paga (spacing before en
    // twips: 780 = 39 pt medidos en v0.94; se exige el orden).
    let hueco = convertir(&fixture("v094-hueco-dos-formas.pdf"), ModoSalida::Fiel);
    let antes: Vec<u32> = hueco
        .doc()
        .split("w:before=\"")
        .skip(1)
        .filter_map(|t| t.split('"').next().and_then(|n| n.parse().ok()))
        .collect();
    assert!(
        antes.iter().any(|&b| b >= 600),
        "hueco de 40 pt pagado, befores: {:?}",
        antes
    );
    for nombre in [
        "v094-hueco-forma.pdf",
        "v094-hueco-forma-centrada.pdf",
        "v094-hueco-forma-primera.pdf",
        "v094-hueco-poco-texto.pdf",
    ] {
        let s = convertir(&fixture(nombre), ModoSalida::Fiel);
        assert!(s.reporte.parrafos >= 1, "{} convierte", nombre);
    }

    // Línea bajo título: solo pBdr, sin forma duplicada, en ambos.
    for s in [ambos("v094-linea-titulo.pdf").0, ambos("v094-linea-titulo.pdf").1] {
        assert!(s.cuenta("pBdr") >= 1);
        assert_eq!(s.cuenta("prst="), 0, "sin línea duplicada como forma");
    }

    // Marcador medido: guion y cuadrado en lvlText, no solo •/o.
    let marc = convertir(&fixture("v094-marcadores.pdf"), ModoSalida::Fiel);
    let numbering = marc.parte("word/numbering.xml");
    assert!(numbering.contains("lvlText w:val=\"-\""), "guion medido");
    assert!(numbering.contains("lvlText w:val=\"▪\""), "cuadrado medido");
    assert!(numbering.contains("lvlText w:val=\"•\""));
}

// R150 (v0.95): cota de memoria declarada (E009 en avisos) y la
// página densa legítima no se degrada.
#[test]
fn corpus_r150_cota_memoria() {
    let trazado = convertir(&fixture("v095-bomba-trazado.pdf"), ModoSalida::Fiel);
    assert!(trazado.doc().contains("Titulo legitimo del trazado"));
    assert!(
        trazado
            .reporte
            .avisos
            .iter()
            .any(|a| a.contains("cota de memoria")),
        "degradación declarada: {:?}",
        trazado.reporte.avisos
    );
    let denso = convertir(&fixture("v095-legitimo-denso.pdf"), ModoSalida::Fiel);
    assert!(
        !denso
            .reporte
            .avisos
            .iter()
            .any(|a| a.contains("cota de memoria")),
        "4.001 fragmentos legítimos sin degradación"
    );
    assert!(denso.doc().contains("Pagina densa legitima"));
}

// La bomba de operadores completa (3.000.000 de Tj, ~18 s y RSS
// acotado) no cabe en la suite normal: queda fijada como fixture
// y se corre con `cargo test -- --ignored corpus_r150_bomba`.
#[test]
#[ignore = "bomba de 3M de operadores: ~18 s, correr a mano"]
fn corpus_r150_bomba_operadores() {
    let s = convertir(&fixture("v095-bomba-operadores.pdf"), ModoSalida::Fiel);
    assert!(
        s.reporte
            .avisos
            .iter()
            .any(|a| a.contains("cota de memoria")),
        "E009 declarado"
    );
}
