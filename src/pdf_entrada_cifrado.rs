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
use crate::pdf_entrada::{
    censar_documento, ConteosArtefacto, Fragmento, atrapar_panico, leer_pagina,
};
use crate::pdf_reparacion::inyectar_pagina_huerfana;
use crate::pdf_entrada_formularios::{
    PdfLeido, TipoCampo, detectar_javascript, leer_adjuntos, leer_campos,
    leer_destinos, leer_etiquetas_pagina, leer_indice_marcadores, leer_metadatos, leer_visibilidad_ocg,
};

/// Carga un PDF desde sus bytes y extrae el texto de todas sus páginas.
pub fn leer_pdf(bytes: &[u8]) -> Result<PdfLeido, Box<dyn Error>> {
    // (v0.42) La API pública de los ejemplos no recibe `&Config`:
    // usa los valores por defecto.
    leer_pdf_con_contrasena(bytes, None, &Config::default())
}

/// Carga un PDF con una contraseña opcional (v0.15, Paquete C;
/// contrato de cifrado fijado en v0.89, R137): si el PDF está
/// cifrado se prueba SOLO la contraseña indicada (como usuario o
/// como propietario), o la vacía como usuario si no se indicó
/// ninguna (documento que se abre sin contraseña). Nunca se
/// adivinan contraseñas conocidas: hasta v0.88 se probaban
/// "user"/"owner"/"password"/"test" y un PDF con clave "test" se
/// abría solo. Si ninguna abre, la carga devuelve error E006 y no
/// hay conversión (antes devolvía un documento vacío marcado y el
/// CLI escribía un Word vacío con salida 2, sobrescribiendo el
/// destino). RC4 (V=1/2, R=2/3) va por lopdf para la clave de
/// usuario y por el módulo propio de abajo para la de propietario
/// (lopdf no la autentica); AES-256 (V=5, R=5/6) va por el módulo
/// propio AES. Otros esquemas (V=4 AES-128, certificado) no se
/// pueden abrir y también salen como E006.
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
    // Cifrado (v0.15, Paquete C; contrato v0.89, R137): si el PDF
    // trae /Encrypt se intenta abrirlo SOLO con la contraseña
    // indicada (usuario o propietario) o, si no se indicó ninguna,
    // con la vacía como usuario. Nunca se adivinan contraseñas:
    // hasta v0.88 se probaban "user"/"owner"/"password"/"test" y un
    // PDF con clave "test" se abría sin pedirla; y la vacía como
    // propietario abría sola un AES con propietario vacío aunque el
    // usuario tuviera clave. Cada intento recarga el documento:
    // descifrar con una contraseña incorrecta no toca nada, pero
    // recargar es la forma segura de que un intento fallido no deje
    // el documento a medias. Si no abre, error E006 y no hay
    // conversión: antes se devolvía un documento vacío marcado y
    // el CLI escribía un Word vacío con «OK» y salida 2,
    // sobrescribiendo el destino si existía.
    let cifrado = doc.is_encrypted();
    // Lista de páginas (v0.26): se calcula una vez aquí y se reusa
    // abajo (totales, destinos, bucle); incluye el camino tolerante
    // cuando lopdf no ve páginas por falta de /Type.
    let paginas_doc = paginas_documento(&doc, &bytes_efectivos);
    let paginas_totales = paginas_doc.len();
    let mut cifrado_abierto = false;
    if cifrado {
        // La contraseña indicada vale como usuario o como
        // propietario; sin indicación solo se prueba la vacía como
        // usuario (el documento se abre sin contraseña por diseño).
        let (pw, permitir_propietario) = match contrasena {
            Some(pw) => (pw, true),
            None => ("", false),
        };
        if let Ok(mut intento) = Document::load_mem(&bytes_efectivos) {
            // (v0.44) AES-256 (V=5): lopdf no lo descifra; usa el
            // módulo propio. El resto (RC4 V=1/2) sigue por lopdf
            // para la clave de usuario y, si la contraseña se
            // indicó, por la recuperación de propietario propia
            // (v0.89: lopdf no autentica la clave de propietario
            // RC4 y hasta v0.88 no abría).
            let abierto = if crate::pdf_entrada_cifrado_aes::es_v5(&intento) {
                crate::pdf_entrada_cifrado_aes::descifrar_documento_aes(
                    &mut intento,
                    pw,
                    permitir_propietario,
                )
                .is_ok()
            } else if intento.decrypt(pw).is_ok() {
                true
            } else if permitir_propietario {
                match Document::load_mem(&bytes_efectivos) {
                    Ok(mut intento_propietario) => {
                        let abierto = recuperar_usuario_rc4(&intento_propietario, pw)
                            .map(|usuario| intento_propietario.decrypt(&usuario).is_ok())
                            .unwrap_or(false);
                        if abierto {
                            intento = intento_propietario;
                        }
                        abierto
                    }
                    Err(_) => false,
                }
            } else {
                false
            };
            if abierto {
                doc = intento;
                cifrado_abierto = true;
            }
        }
        if !cifrado_abierto {
            // (v0.89, R137) Sin clave válida no hay conversión:
            // error E006 de verdad, antes de escribir ningún .docx
            // (el destino no se crea ni se sobrescribe). El mensaje
            // distingue si la contraseña indicada no abrió el
            // archivo o si hace falta indicarla.
            let mensaje_e006 = if contrasena.is_some() {
                "el PDF está cifrado y la contraseña indicada con --password no lo abrió (ni como usuario ni como propietario); no se escribió ningún Word"
            } else {
                "el PDF está cifrado y hace falta la contraseña (--password); no se escribió ningún Word"
            };
            log_error(
                Some(CodigoError::CifradoSinContrasena),
                "cifrado",
                mensaje_e006,
            );
            return Err(ErrorNwish::nuevo(
                CodigoError::CifradoSinContrasena,
                mensaje_e006,
            )
            .con_contexto("cifrado")
            .a_box());
        }
    }
    // Censo independiente (v0.91, R140): denominador del
    // verificador levantado del árbol de páginas y de los flujos
    // crudos, ya descifrado el documento y ANTES de extraer
    // ninguna página, para que lo que la extracción pierda no
    // desaparezca también del denominador.
    let censo = censar_documento(&doc, &paginas_doc, bytes);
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
    // Presupuesto global de memoria (v0.95, R150): lo generado por
    // las páginas anteriores cuenta contra la cota de documento.
    let mut presupuesto: (usize, usize, usize) = (0, 0, 0);
    for (num, id_pagina) in paginas_doc.iter() {
        let pagina = leer_pagina(&doc, *num, *id_pagina, &ocg_visible, &paginas_por_id, &destinos, config, presupuesto)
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
        presupuesto.0 += pagina.fragmentos.len()
            + pagina.imagenes.len()
            + pagina.reglas_horizontales.len()
            + pagina.reglas_verticales.len()
            + pagina.rellenos.len()
            + pagina.lineas_finas.len()
            + pagina.degradados.len()
            + pagina.dibujos.len()
            + pagina
                .dibujos
                .iter()
                .map(|d| d.polilineas.iter().map(|p| p.len()).sum::<usize>())
                .sum::<usize>();
        presupuesto.2 += pagina.imagenes.iter().map(|i| i.datos.len()).sum::<usize>();
        presupuesto.1 += pagina.fragmentos.iter().map(|f| f.texto.len()).sum::<usize>();
        paginas.push(pagina);
    }
    let contenido_oculto = paginas.iter().map(|p| p.contenido_oculto).sum();
    // Artefactos de todo el documento (v0.87, R135).
    let mut artefactos = ConteosArtefacto::default();
    for p in &paginas {
        artefactos.sumar(&p.artefactos);
    }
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
            artefacto: None,
            glifos_x: Vec::new(),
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
        cifrado_abierto,
        paginas_totales,
        campos,
        capas,
        contenido_oculto,
        artefactos,
        adjuntos: leer_adjuntos(&doc),
        destinos_paginas,
        indice_marcadores,
        dibujos_agrupados,
        racimos_dibujos,
        etiquetas_pagina,
        tiene_javascript,
        reparado_xref: reparado_completo,
        objetos_recuperados,
        censo,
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
                        // (v0.91, R140) El censo que manda es el
                        // del archivo original, no el del reparado:
                        // la reparación puede dejar legible (vacío)
                        // un flujo que en el original no se podía
                        // descomprimir, y el denominador perdería
                        // la pérdida. Si la reparación recuperó
                        // fragmentos, la página no cuenta perdida.
                        reparado.censo = resultado.censo.clone();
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

/// Relleno estándar de contraseñas del manejador de seguridad
/// (ISO 32000, §7.6.3.3): la contraseña se completa a 32 bytes con
/// esta constante.
const RELLENO_CLAVE: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

/// Recupera la contraseña de usuario (rellenada a 32 bytes) desde
/// la de propietario en el manejador estándar RC4 (V=1/2, R=2/3),
/// algoritmo de autenticación de propietario de ISO 32000
/// §7.6.3.3: la clave de propietario sale de MD5 de la contraseña
/// rellenada (50 vueltas más si R>=3) y con ella se descifra /O
/// con RC4 (en R>=3, 20 pasadas con la clave XOR 19..0). lopdf
/// solo autentica la clave de usuario, así que hasta v0.88 la de
/// propietario RC4 no abría (hallazgo lateral de la auditoría
/// v0.86). El resultado se pasa a `Document::decrypt`, que lo
/// valida contra /U: si la contraseña de propietario era
/// incorrecta, lo recuperado es basura y la validación falla.
/// `None` si el diccionario no es RC4 R=2/3 o falta /O.
pub(crate) fn recuperar_usuario_rc4(doc: &Document, contrasena: &str) -> Option<Vec<u8>> {
    let dict = doc.get_encrypted().ok()?;
    let v = dict.get(b"V").and_then(|o| o.as_i64()).unwrap_or(0);
    let r = dict.get(b"R").and_then(|o| o.as_i64()).unwrap_or(0);
    if !(1..=2).contains(&v) || !(2..=3).contains(&r) {
        return None;
    }
    let bits = dict.get(b"Length").and_then(|o| o.as_i64()).unwrap_or(40);
    let largo_clave = (bits / 8) as usize;
    if !(5..=16).contains(&largo_clave) {
        return None;
    }
    let o = dict.get(b"O").ok()?.as_str().ok()?;
    if o.len() != 32 {
        return None;
    }
    let mut rellenada = [0u8; 32];
    let pw = contrasena.as_bytes();
    let n = pw.len().min(32);
    rellenada[..n].copy_from_slice(&pw[..n]);
    rellenada[n..].copy_from_slice(&RELLENO_CLAVE[..32 - n]);
    let mut dig = md5(&rellenada);
    if r >= 3 {
        for _ in 0..50 {
            dig = md5(&dig[..largo_clave]);
        }
    }
    let clave = &dig[..largo_clave];
    let mut datos = o.to_vec();
    if r == 2 {
        datos = rc4(clave, &datos);
    } else {
        for i in (0..=19u8).rev() {
            let clave_i: Vec<u8> = clave.iter().map(|b| b ^ i).collect();
            datos = rc4(&clave_i, &datos);
        }
    }
    Some(datos)
}

/// RC4 (KSA + PRGA) propio: lopdf trae el suyo pero no lo expone,
/// y no se añade una dependencia por 20 líneas.
pub(crate) fn rc4(clave: &[u8], datos: &[u8]) -> Vec<u8> {
    let mut s: [u8; 256] = [0; 256];
    for (i, v) in s.iter_mut().enumerate() {
        *v = i as u8;
    }
    let mut j = 0usize;
    for i in 0..256 {
        j = (j + s[i] as usize + clave[i % clave.len()] as usize) % 256;
        s.swap(i, j);
    }
    let (mut i, mut j) = (0usize, 0usize);
    datos
        .iter()
        .map(|b| {
            i = (i + 1) % 256;
            j = (j + s[i] as usize) % 256;
            s.swap(i, j);
            b ^ s[(s[i] as usize + s[j] as usize) % 256]
        })
        .collect()
}

/// MD5 (RFC 1321) propio, por la misma razón que el RC4: hace
/// falta para la clave de propietario y el motor no trae la
/// dependencia. Solo se usa sobre contraseñas rellenadas (32
/// bytes) y resúmenes cortos, nunca como seguridad nueva: es el
/// algoritmo que manda el formato PDF RC4.
pub(crate) fn md5(datos: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];
    let mut mensaje = datos.to_vec();
    let bits = (datos.len() as u64) * 8;
    mensaje.push(0x80);
    while mensaje.len() % 64 != 56 {
        mensaje.push(0);
    }
    mensaje.extend_from_slice(&bits.to_le_bytes());
    let (mut a0, mut b0, mut c0, mut d0): (u32, u32, u32, u32) =
        (0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476);
    for trozo in mensaje.chunks_exact(64) {
        let mut m = [0u32; 16];
        for i in 0..16 {
            m[i] = u32::from_le_bytes([
                trozo[i * 4],
                trozo[i * 4 + 1],
                trozo[i * 4 + 2],
                trozo[i * 4 + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let suma = a
                .wrapping_add(f)
                .wrapping_add(K[i])
                .wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(suma.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut salida = [0u8; 16];
    salida[0..4].copy_from_slice(&a0.to_le_bytes());
    salida[4..8].copy_from_slice(&b0.to_le_bytes());
    salida[8..12].copy_from_slice(&c0.to_le_bytes());
    salida[12..16].copy_from_slice(&d0.to_le_bytes());
    salida
}

#[cfg(test)]
mod pruebas_cifrado {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{:02x}", x)).collect()
    }

    #[test]
    fn md5_vectores_conocidos() {
        assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            hex(&md5(b"The quick brown fox jumps over the lazy dog")),
            "9e107d9d372bb6826bd81d3542a419d6"
        );
    }

    #[test]
    fn rc4_vector_conocido() {
        assert_eq!(hex(&rc4(b"Key", b"Plaintext")), "bbf316e8d940af0ad3");
        assert_eq!(hex(&rc4(b"Wiki", b"pedia")), "1021bf0420");
    }
}
