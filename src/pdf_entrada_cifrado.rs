//! Pdf entrada cifrado (v0.41, punto 5).
//!
//! Código movido sin cambios desde src/pdf_entrada.rs; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use crate::config::Config;
use lopdf::Document;
use std::collections::HashMap;
use std::error::Error;
use crate::registro_logs::{log_aviso, log_error, CodigoError, ErrorNwish};
use crate::pdf_reparacion::{paginas_documento, reparar_pdf, reparar_xref_generacion};
use crate::pdf_entrada::{Fragmento, atrapar_panico, leer_pagina};
use crate::pdf_reparacion::inyectar_pagina_huerfana;
use crate::pdf_entrada_formularios::{
    MetadatosPdf, PdfLeido, TipoCampo, detectar_javascript, leer_adjuntos, leer_campos,
    leer_destinos, leer_etiquetas_pagina, leer_indice_marcadores, leer_metadatos, leer_visibilidad_ocg,
};

/// Carga un PDF desde sus bytes y extrae el texto de todas sus páginas.
pub fn leer_pdf(bytes: &[u8]) -> Result<PdfLeido, Box<dyn Error>> {
    // (v0.42) La API pública de los ejemplos no recibe `&Config`:
    // usa los valores por defecto.
    leer_pdf_con_contrasena(bytes, None, &Config::default())
}

/// Carga un PDF con una contraseña opcional (v0.15, Paquete C): si el
/// PDF está cifrado se prueba primero esa contraseña y luego las
/// conocidas ("", "user", "owner", "password", "test"). lopdf 0.31 solo
/// descifra el manejador estándar RC4 (V=1/2, R=2/3); el AES-256
/// (V=5, R=5/6) y el cifrado con certificado no se pueden abrir y
/// quedan como `cifrado_sin_contrasena` con aviso claro en el reporte.
pub fn leer_pdf_con_contrasena(
    bytes: &[u8],
    contrasena: Option<&str>,
    config: &Config,
) -> Result<PdfLeido, Box<dyn Error>> {
    leer_pdf_con_contrasena_interno(bytes, contrasena, true, config)
}

/// ¿El archivo tiene pinta de PDF? (v0.34) Tiene cabecera %PDF o al
/// menos una cabecera de objeto indirecto (`N M obj`). La carga
/// tolerante (v0.26) acepta basura antes de la cabecera e incluso un
/// archivo sin cabecera si trae objetos, así que solo se responde
/// "no" cuando no hay ni una cosa ni la otra: en ese caso ningún
/// intento de carga puede funcionar y el fallo es E002 (cabecera
/// rota / no es un PDF) en vez del genérico E003 de la reparación.
pub(crate) fn tiene_pinta_de_pdf(bytes: &[u8]) -> bool {
    if bytes.windows(4).any(|w| w == b"%PDF") {
        return true;
    }
    // Cabecera de objeto: dígitos, espacio, dígitos, espacio, "obj".
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if &bytes[i..i + 4] == b" obj" {
            let mut j = i;
            while j > 0 && bytes[j - 1].is_ascii_digit() {
                j -= 1;
            }
            if j < i && j > 0 && bytes[j - 1] == b' ' {
                let mut k = j - 1;
                while k > 0 && bytes[k - 1].is_ascii_digit() {
                    k -= 1;
                }
                if k < j - 1 {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

/// Cuerpo de `leer_pdf_con_contrasena`. `permitir_reintento` dice si,
/// al final, se puede intentar la reparación completa una vez más
/// (v0.17): solo en la primera pasada; el reintento no reintenta.
pub(crate) fn leer_pdf_con_contrasena_interno(
    bytes: &[u8],
    contrasena: Option<&str>,
    permitir_reintento: bool,
    config: &Config,
) -> Result<PdfLeido, Box<dyn Error>> {
    // (v0.34) Ni cabecera ni objetos: no es un PDF válido. Se
    // detecta aquí, antes de los intentos de carga, para que el fallo
    // salga con el código E002 y no con el E003 genérico de la
    // reparación (que es lo que salía para un archivo de texto con
    // extensión .pdf).
    if !tiene_pinta_de_pdf(bytes) {
        log_error(
            Some(CodigoError::CabeceraRota),
            "carga del PDF",
            "el archivo no trae cabecera %PDF ni objetos: no parece un PDF válido",
        );
        return Err(ErrorNwish::nuevo(
            CodigoError::CabeceraRota,
            "el archivo no trae cabecera %PDF ni objetos: no parece un PDF válido",
        )
        .con_contexto("carga del PDF")
        .a_box());
    }
    // Carga tolerante en tres intentos (v0.16): estricta, reparación
    // de generación (v0.6, Pillow) y reparación completa de
    // xref/trailer + /Length. La completa solo se acepta si el
    // documento trae al menos una página y, al final de la extracción,
    // contenido legible en al menos una: un archivo deliberadamente
    // roto no debe "resucitar" como un Word vacío o con basura.
    // Se guardan los bytes que cargaron: si el PDF además está
    // cifrado, los intentos de contraseña deben hacerse sobre esos
    // bytes reparados, no sobre los originales rotos.
    // La carga misma puede panicar dentro de lopdf (rayon) si la tabla
    // de objetos está corrupta: se atrapa y se devuelve error limpio.
    let carga = atrapar_panico(
        || {
            if let Ok(d) = Document::load_mem(bytes) {
                return Ok((d, bytes.to_vec(), false, 0usize));
            }
            let generacion = reparar_xref_generacion(bytes);
            if let Ok(d) = Document::load_mem(&generacion) {
                return Ok((d, generacion, false, 0usize));
            }
            let (completo, n_objetos) = reparar_pdf(bytes)
                .ok_or_else(|| Box::<dyn Error>::from("reparación completa imposible"))?;
            let mut d = Document::load_mem(&completo)?;
            if paginas_documento(&d, &completo).is_empty() {
                // Último recurso (v0.29): falta el objeto página; se
                // intenta reconstruirlo de su stream huérfano.
                inyectar_pagina_huerfana(&mut d);
            }
            if paginas_documento(&d, &completo).is_empty() {
                return Err(Box::<dyn Error>::from(
                    "reparación completa sin páginas",
                ));
            }
            Ok((d, completo, true, n_objetos))
        },
        "El PDF está dañado y no se pudo leer (tabla de objetos corrupta)",
    );
    // (v0.34) El fallo de carga pasa por el log con su código: antes
    // salía solo "Error: ..." en el CLI y el motivo quedaba en el
    // mensaje; ahora queda registrado con hora, código y contexto, y
    // el error que sube ya trae el código (E003/E004...).
    let (doc, bytes_efectivos, reparado_completo, objetos_recuperados) = match carga {
        Ok(v) => v,
        Err(e) => {
            let en = ErrorNwish::de_error(e.as_ref());
            log_error(
                Some(en.codigo),
                "carga del PDF",
                &format!("{}: {}", en.codigo.titulo(), en.detalle),
            );
            return Err(en.a_box());
        }
    };
    if reparado_completo {
        log_aviso(
            None,
            "carga del PDF",
            &format!(
                "la tabla de referencias (xref) estaba dañada y se reconstruyó para poder leer el archivo ({} objetos recuperados)",
                objetos_recuperados
            ),
        );
    }
    let mut doc = doc;
    // Último recurso (v0.29): si la carga (estricta o reparada) no
    // dejó ninguna página, se intenta reconstruir la que falta de su
    // stream huérfano. No toca fuentes ni el reintento de reparación.
    if paginas_documento(&doc, &bytes_efectivos).is_empty() {
        inyectar_pagina_huerfana(&mut doc);
    }
    // Cifrado (v0.15, Paquete C): si el PDF trae /Encrypt se intenta
    // abrirlo. Cada intento recarga el documento: descifrar con una
    // contraseña incorrecta no toca nada, pero recargar es la forma
    // segura de que un intento fallido no deje el documento a medias.
    let cifrado = doc.is_encrypted();
    // Lista de páginas (v0.26): se calcula una vez aquí y se reusa
    // abajo (totales, destinos, bucle); incluye el camino tolerante
    // cuando lopdf no ve páginas por falta de /Type.
    let paginas_doc = paginas_documento(&doc, &bytes_efectivos);
    let paginas_totales = paginas_doc.len();
    let mut cifrado_abierto = false;
    if cifrado {
        let mut candidatos: Vec<String> = Vec::new();
        if let Some(pw) = contrasena {
            candidatos.push(pw.to_string());
        }
        for pw in ["", "user", "owner", "password", "test"] {
            candidatos.push(pw.to_string());
        }
        for pw in &candidatos {
            if let Ok(mut intento) = Document::load_mem(&bytes_efectivos) {
                // (v0.44) AES-256 (V=5): lopdf no lo descifra; usa el
                // módulo propio. El resto (RC4 V=1/2) sigue por lopdf.
                let abierto = if crate::pdf_entrada_cifrado_aes::es_v5(&intento) {
                    crate::pdf_entrada_cifrado_aes::descifrar_documento_aes(&mut intento, pw)
                        .is_ok()
                } else {
                    intento.decrypt(pw).is_ok()
                };
                if abierto {
                    doc = intento;
                    cifrado_abierto = true;
                    break;
                }
            }
        }
        if !cifrado_abierto {
            // Sin contraseña no se puede leer nada: se devuelve el
            // documento vacío pero marcado, para que el reporte avise
            // con claridad en vez de salir un Word vacío en silencio
            // (como pasaba hasta la v0.14: el 005 salía LIMPIO).
            // (v0.34) El fallo queda en el log con su código E006:
            // la conversión "termina" con un Word vacío, pero el
            // motivo ya no depende solo del reporte.
            // (v0.44) El mensaje distingue los dos casos: si el
            // usuario indicó una contraseña con --password y no abrió
            // el archivo, se dice así; si no dio ninguna, se dice que
            // hace falta la contraseña.
            let mensaje_e006 = if contrasena.is_some() {
                "el PDF está cifrado y la contraseña indicada con --password no lo abrió (tampoco las contraseñas conocidas); el documento Word quedará vacío"
            } else {
                "el PDF está cifrado y ninguna contraseña (las conocidas) lo abrió: hace falta la contraseña; el documento Word quedará vacío"
            };
            log_error(
                Some(CodigoError::CifradoSinContrasena),
                "cifrado",
                mensaje_e006,
            );
            return Ok(PdfLeido {
                paginas: Vec::new(),
                fuentes_mapeadas: Vec::new(),
                etiquetado: false,
                elementos_estructura: 0,
                idioma: None,
                imagenes_con_descripcion: 0,
                sombreados_aproximados: 0,
                modos_fusion: 0,
                mascaras_suavizado: 0,
                tamano_fuente_reserva: Vec::new(),
                metadatos: MetadatosPdf::default(),
                cifrado: true,
                cifrado_sin_contrasena: true,
                cifrado_contrasena_indicada: contrasena.is_some(),
                cifrado_abierto: false,
                paginas_totales,
                campos: Vec::new(),
                capas: Vec::new(),
                contenido_oculto: 0,
                adjuntos: Vec::new(),
                destinos_paginas: Vec::new(),
                indice_marcadores: Vec::new(),
                dibujos_agrupados: 0,
                racimos_dibujos: 0,
                etiquetas_pagina: Vec::new(),
                tiene_javascript: detectar_javascript(&doc),
                reparado_xref: reparado_completo,
                objetos_recuperados,
            });
        }
    }
    // Capas OCG (v0.15, Paquete C): su visibilidad se lee una vez
    // del catálogo y se pasa a cada página.
    let (ocg_visible, capas) = leer_visibilidad_ocg(&doc);
    // Destinos internos (v0.15, Paquete C): mapa id de objeto de página
    // -> nº de página y destinos con nombre -> nº de página.
    let paginas_por_id: HashMap<lopdf::ObjectId, u32> = paginas_doc
        .iter()
        .map(|(num, id)| (*id, *num))
        .collect();
    let destinos = leer_destinos(&doc, &paginas_por_id);
    // Índice de marcadores (v0.75, R72): se hereda como
    // navegación del Word, sin índice visible inventado.
    let indice_marcadores = leer_indice_marcadores(&doc, &paginas_por_id, &destinos);
    let mut paginas = Vec::new();
    for (num, id_pagina) in paginas_doc.iter() {
        let pagina = leer_pagina(&doc, *num, *id_pagina, &ocg_visible, &paginas_por_id, &destinos, config)
            .map_err(|e| {
                // (v0.34) El fallo de una página lleva su contexto:
                // antes el error subía sin decir en qué página falló.
                let en = ErrorNwish::de_error(e.as_ref())
                    .con_contexto(format!("página {}", num));
                log_error(
                    Some(en.codigo),
                    &format!("página {}", num),
                    &format!("{}: {}", en.codigo.titulo(), en.detalle),
                );
                en.a_box()
            })?;
        paginas.push(pagina);
    }
    let contenido_oculto = paginas.iter().map(|p| p.contenido_oculto).sum();
    // Páginas con campos de formulario (v0.15): se marcan para que la
    // reconstrucción no les ponga el marcador de página vacía.
    let campos = leer_campos(&doc);
    for p in paginas.iter_mut() {
        p.tiene_campos = campos.iter().any(|c| c.pagina == p.numero);
    }
    // Páginas que llevan marcador en el Word: destinos con nombre más
    // las páginas a las que apuntan los enlaces /GoTo de cada página.
    let mut destinos_paginas: Vec<u32> = destinos.values().copied().collect();
    for p in &paginas {
        destinos_paginas.extend(p.destinos_enlace.iter().copied());
    }
    destinos_paginas.sort_unstable();
    destinos_paginas.dedup();
    let mut fuentes_mapeadas: Vec<(String, String)> = Vec::new();
    for p in &paginas {
        for par in &p.fuentes_mapeadas {
            if !fuentes_mapeadas.iter().any(|(o, _)| *o == par.0) {
                fuentes_mapeadas.push(par.clone());
            }
        }
    }
    // Formularios AcroForm (v0.15, Paquete C): el valor de cada campo
    // no está dibujado como texto en el contenido de la página (vive
    // en /V y en la apariencia del widget, que el motor no ejecuta),
    // así que se inyecta como fragmento en su rectángulo para que salga
    // en su sitio, junto a su etiqueta, como control de contenido
    // (w:sdt). Un campo de texto vacío no deja fragmento (nada que
    // escribir); una casilla/radio deja su glifo de estado; un botón
    // de acción no tiene valor que convertir.
    for campo in &campos {
        let texto = match campo.tipo {
            TipoCampo::Texto | TipoCampo::Combo | TipoCampo::Lista => {
                if campo.valor.is_empty() {
                    continue;
                }
                campo.valor.clone()
            }
            TipoCampo::Casilla => {
                if campo.seleccionado {
                    "☑".to_string()
                } else {
                    "☐".to_string()
                }
            }
            TipoCampo::Radio => {
                if campo.seleccionado {
                    "●".to_string()
                } else {
                    "○".to_string()
                }
            }
            TipoCampo::Boton => continue,
        };
        if campo.pagina == 0 || campo.pagina as usize > paginas.len() {
            continue;
        }
        let ancho_rect = campo.x1 - campo.x0;
        let alto_rect = campo.y1 - campo.y0;
        if ancho_rect < 2.0 || alto_rect < 2.0 {
            continue;
        }
        let tamano = campo
            .tamano
            .unwrap_or_else(|| (alto_rect - 2.0).clamp(8.0, 14.0));
        let pagina = &mut paginas[(campo.pagina - 1) as usize];
        // Línea base: el centro vertical del rectángulo más un poco
        // (la base queda por debajo del centro del texto), para que
        // el valor se agrupe con la línea de su etiqueta.
        let centro_pdf = (campo.y0 + campo.y1) / 2.0;
        let y_base = pagina.alto_pt - centro_pdf + tamano * 0.35;
        pagina.fragmentos.push(Fragmento {
            texto,
            x: campo.x0,
            y: y_base,
            tamano,
            negrita: false,
            cursiva: false,
            ancho: ancho_rect,
            color: None,
            fuente: String::new(),
            enlace: None,
            enlace_interno: None,
            angulo: 0.0,
            vertical: false,
            nota_pie: None,
            subrayado: false,
            tachado: false,
            orden: u32::MAX,
            desplazamiento: 0.0,
            resaltado: None,
            mcid: None,
            orden_estructura: None,
            rol_estructura: None,
            lang: None,
            campo_formulario: Some(campo.nombre.clone()),
            de_ocr: false,
        });
    }
    // Árbol de estructura (v0.14, Paquete B): si el PDF está etiquetado,
    // cada fragmento y cada imagen se anota con su elemento del árbol
    // (orden de lectura, rol, descripción). Los PDF sin etiquetar
    // quedan exactamente como antes.
    let mut etiquetado = false;
    let mut elementos_estructura = 0usize;
    let mut idioma = None;
    let mut imagenes_con_descripcion = 0usize;
    let paginas_por_id: HashMap<lopdf::ObjectId, u32> =
        doc.get_pages().into_iter().map(|(n, id)| (id, n)).collect();
    if let Some(est) = crate::estructura::leer_estructura(&doc, &paginas_por_id) {
        etiquetado = true;
        elementos_estructura = est.elementos;
        idioma = est
            .idioma
            .as_deref()
            .map(crate::estructura::idioma_word);
        for pagina in &mut paginas {
            for frag in &mut pagina.fragmentos {
                if let Some(mcid) = frag.mcid {
                    if let Some(el) = est.por_mcid.get(&(pagina.numero, mcid)) {
                        frag.orden_estructura = Some(el.orden);
                        frag.rol_estructura = Some(el.rol);
                        // /Lang del elemento (v0.17, Paquete D): el
                        // idioma de este fragmento, normalizado para
                        // Word; None = el del documento.
                        frag.lang = el
                            .lang
                            .as_deref()
                            .map(crate::estructura::idioma_word);
                    }
                }
            }
            for img in &mut pagina.imagenes {
                // La descripción llega por el MCID de la figura o por
                // su OBJR (/Obj = el XObject de la imagen).
                if let Some(mcid) = img.mcid {
                    if let Some(el) = est.por_mcid.get(&(pagina.numero, mcid)) {
                        if let Some(alt) = &el.alt {
                            img.descripcion = Some(alt.clone());
                        }
                    }
                }
                if img.descripcion.is_none() {
                    if let Some(el) = est.por_objeto.get(&img.id_objeto) {
                        if let Some(alt) = &el.alt {
                            img.descripcion = Some(alt.clone());
                        }
                    }
                }
                if img.descripcion.is_some() {
                    imagenes_con_descripcion += 1;
                }
            }
        }
    }
    // Guarda de la reparación completa (v0.16): si hubo que reparar
    // la xref para poder leer el archivo, la reparación solo se acepta
    // si recuperó contenido legible (texto, imágenes, dibujos o campos
    // de formulario) en al menos una página. Sin esta guarda, un
    // archivo deliberadamente roto resucitaba como un Word vacío (5
    // archivos del corpus: 2 T de estándares y 3 fuzz). Un PDF en
    // blanco legítimo no pasa por aquí: su carga estricta funciona y
    // `reparado_completo` es falso. (El marcador "[Página sin texto
    // convertible...]" se eliminó en v0.17: ya no se escribe en el
    // cuerpo del documento.)
    if reparado_completo
        && !paginas.iter().any(|p| {
            p.fragmentos.iter().any(|f| !f.texto.trim().is_empty())
                || !p.imagenes.is_empty()
                || !p.dibujos.is_empty()
                || p.dibujos_agrupados > 0
                || p.tiene_campos
        })
    {
        // (v0.34) La reparación falló en silencio hasta aquí: el
        // error genérico no decía que el archivo quedó sin contenido
        // legible. Ahora lleva el código E005 y queda en el log.
        log_error(
            Some(CodigoError::SinContenidoLegible),
            "reparación",
            "la reparación no recuperó contenido legible (ni texto, ni imágenes, ni dibujos, ni campos de formulario) en ninguna página",
        );
        return Err(ErrorNwish::nuevo(
            CodigoError::SinContenidoLegible,
            "la reparación no recuperó contenido legible",
        )
        .con_contexto("reparación completa de xref")
        .a_box());
    }
    let dibujos_agrupados = paginas.iter().map(|p| p.dibujos_agrupados).sum();
    let racimos_dibujos = paginas.iter().map(|p| p.racimos_dibujos).sum();
    let sombreados_aproximados = paginas.iter().map(|p| p.sombreados_aproximados).sum();
    let modos_fusion = paginas.iter().map(|p| p.modos_fusion).sum();
    let mascaras_suavizado = paginas.iter().map(|p| p.mascaras_suavizado).sum();
    let tamano_fuente_reserva = paginas
        .iter()
        .flat_map(|p| p.tamano_fuente_reserva.iter().copied())
        .collect();
    let etiquetas_pagina = leer_etiquetas_pagina(&doc);
    let tiene_javascript = detectar_javascript(&doc);
    let metadatos = leer_metadatos(&doc);
    let resultado = PdfLeido {
        paginas,
        fuentes_mapeadas,
        etiquetado,
        elementos_estructura,
        idioma,
        imagenes_con_descripcion,
        sombreados_aproximados,
        modos_fusion,
        mascaras_suavizado,
        tamano_fuente_reserva,
        metadatos,
        cifrado,
        cifrado_sin_contrasena: false,
        cifrado_contrasena_indicada: false,
        cifrado_abierto,
        paginas_totales,
        campos,
        capas,
        contenido_oculto,
        adjuntos: leer_adjuntos(&doc),
        destinos_paginas,
        indice_marcadores,
        dibujos_agrupados,
        racimos_dibujos,
        etiquetas_pagina,
        tiene_javascript,
        reparado_xref: reparado_completo,
        objetos_recuperados,
    };
    // /Length corto con carga estricta exitosa (v0.17): la carga no
    // falló, así que la reparación completa no se disparó, pero una
    // página salió vacía pese a traer contenido: su /Length mentía y
    // lopdf leyó solo una parte del stream. Se intenta la reparación
    // una vez y solo se acepta si recupera contenido legible en una
    // página que antes salía vacía. Una página en blanco legítima no
    // dispara nada (su stream está vacío y la reparación no recupera
    // nada), y un archivo cifrado sin contraseña no llega aquí.
    if permitir_reintento && !reparado_completo {
        // Una página también dispara el reintento si usó la fuente
        // por defecto (v0.28): la reparación puede recuperar las
        // fuentes reales y el contenido que la carga estricta no vio.
        let alguna_vacia = resultado.paginas.iter().any(|p| {
            p.uso_fuente_defecto
                || (p.fragmentos.is_empty()
                    && p.imagenes.is_empty()
                    && p.dibujos.is_empty()
                    && p.dibujos_agrupados == 0
                    && !p.tiene_campos
                    && p.reglas_horizontales.is_empty()
                    && p.reglas_verticales.is_empty()
                    && p.rellenos.is_empty()
                    && p.degradados.is_empty())
        });
        if alguna_vacia {
            if let Some((reparados, n_objetos)) = reparar_pdf(&bytes_efectivos) {
                if let Ok(mut reparado) =
                    leer_pdf_con_contrasena_interno(&reparados, contrasena, false, config)
                {
                    let recupero = reparado.paginas.iter().any(|p| {
                        p.fragmentos.iter().any(|f| !f.texto.trim().is_empty())
                            || !p.imagenes.is_empty()
                            || !p.dibujos.is_empty()
                            || p.tiene_campos
                    });
                    if recupero {
                        reparado.reparado_xref = true;
                        reparado.objetos_recuperados = n_objetos;
                        return Ok(reparado);
                    }
                }
            }
            // (v0.34) El reintento no recuperó nada: queda en el log
            // como aviso y la conversión sigue con lo que dio la
            // carga estricta (el guardia de contenido avisará si la
            // mayoría de las páginas salió vacía).
            log_aviso(
                Some(CodigoError::SinContenidoLegible),
                "reparación",
                "se intentó la reparación completa porque una página salió vacía o usó la fuente por defecto, y no recuperó contenido nuevo; se conserva el resultado de la carga estricta",
            );
        }
    }
    Ok(resultado)
}
