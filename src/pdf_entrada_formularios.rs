//! Pdf entrada formularios (v0.41, punto 5).
//!
//! Código movido sin cambios desde src/pdf_entrada.rs; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use lopdf::{Dictionary, Document, Object};
use std::collections::HashMap;
use std::io::Cursor;
use crate::pdf_reparacion::{dict_get, nombre_a_str, resolver};
use crate::pdf_entrada::{CensoIndependiente, ConteosArtefacto, PaginaExtraida};
use crate::pdf_entrada_texto::{cadena_pdf_a_str, fecha_pdf_a_iso};
use crate::pdf_entrada_filtros::descomprimir_stream;

/// Resultado de leer un PDF completo.
#[derive(Debug)]
pub struct PdfLeido {
    pub paginas: Vec<PaginaExtraida>,
    /// El PDF trae /Encrypt (v0.15, Paquete C).
    pub cifrado: bool,
    /// Cifrado y se abrió con la contraseña indicada (usuario o
    /// propietario) o con la vacía de usuario (v0.89, R137: sin
    /// clave válida la lectura devuelve error E006, no un
    /// documento vacío). El contenido se leyó normal.
    pub cifrado_abierto: bool,
    /// Páginas totales del PDF según su árbol de páginas.
    pub paginas_totales: usize,
    /// Campos de formulario AcroForm del PDF (v0.15, Paquete C).
    pub campos: Vec<CampoFormulario>,
    /// Capas de contenido opcional (OCG) del PDF: (nombre, visible),
    /// en el orden de /OCProperties (v0.15, Paquete C).
    pub capas: Vec<(String, bool)>,
    /// Archivos adjuntos del PDF (v0.15, Paquete C).
    pub adjuntos: Vec<AdjuntoPdf>,
    /// Páginas destino de los enlaces internos y destinos con nombre
    /// del PDF (v0.15, Paquete C): cada una lleva un marcador
    /// ("dest_N") al inicio de su contenido en el Word. Solo las
    /// páginas que el PDF sí señala; nunca se inventa un marcador.
    pub destinos_paginas: Vec<u32>,
    /// Índice de marcadores del PDF (/Outlines, v0.75 R72):
    /// (título, página destino 1-based, nivel desde 1). Se hereda
    /// como marcadores de navegación del Word; nunca se inventa
    /// un índice visible (la orden «quitar el índice siempre» es
    /// sobre contenido inventado, no sobre marcadores reales).
    pub indice_marcadores: Vec<(String, u32, u32)>,
    /// Dibujos de vectores agrupados en racimos densos (v0.15).
    pub dibujos_agrupados: usize,
    /// Racimos densos de dibujos formados (v0.15).
    pub racimos_dibujos: usize,
    /// Etiquetas de página (/PageLabels, v0.15): un rango por
    /// entrada (v0.18, con estilo e inicio para el pgNumType).
    pub etiquetas_pagina: Vec<RangoEtiqueta>,
    /// El PDF trae JavaScript (v0.18): el código no se convierte y
    /// nunca se ejecuta; solo se avisa en el reporte.
    pub tiene_javascript: bool,
    /// Fragmentos e imágenes descartados por estar en capas ocultas.
    pub contenido_oculto: usize,
    /// Artefactos de todo el documento (v0.87, R135): encabezado/pie
    /// declarados conservados y texto de artefacto descartado por
    /// clase, sumado de las páginas.
    pub artefactos: ConteosArtefacto,
    /// Fuentes reescritas a su gemela métrica en todo el documento:
    /// (familia del PDF, familia escrita), sin repetir.
    pub fuentes_mapeadas: Vec<(String, String)>,
    /// El PDF trae árbol de estructura (está etiquetado, v0.14).
    pub etiquetado: bool,
    /// El PDF se abrió gracias a la reparación completa de
    /// xref/trailer + /Length (v0.16): la tabla de referencias estaba
    /// dañada y se reconstruyó para poder leerlo.
    pub reparado_xref: bool,
    /// Objetos recuperados por la reparación completa de xref (v0.16).
    pub objetos_recuperados: usize,
    /// Elementos de estructura registrados (MCID + OBJR).
    pub elementos_estructura: usize,
    /// Idioma mayoritario del contenido (/Lang), ya normalizado para
    /// Word (p. ej. "es-MX", "en-US").
    pub idioma: Option<String>,
    /// Imágenes con texto alternativo (/Alt del árbol).
    pub imagenes_con_descripcion: usize,
    /// Sombreados Gouraud/Coons y patrones de mosaico aproximados con
    /// su color dominante (v0.17, Paquete D).
    pub sombreados_aproximados: usize,
    /// Usos de un modo de fusión distinto de Normal (BM, v0.17).
    pub modos_fusion: usize,
    /// Usos de una máscara de suavizado (SMask, v0.17).
    pub mascaras_suavizado: usize,
    /// Tamaños de fuente usados como reserva para un Tf sin tamaño
    /// válido en todo el documento (v0.30): se avisan en el reporte.
    pub tamano_fuente_reserva: Vec<f32>,
    /// Denominador independiente del verificador (v0.91, R140):
    /// censo del original (páginas declaradas, flujos /Contents
    /// declarados contra legibles, operadores de texto e imagen,
    /// %%EOF) levantado antes de extraer, para que una página
    /// perdida en un truncado no pueda puntuar 100%.
    pub censo: CensoIndependiente,
    /// Metadatos del PDF (/Info + XMP, v0.17, Paquete D): van a las
    /// propiedades del .docx (core.xml).
    pub metadatos: MetadatosPdf,
}

/// Tipo de un campo de formulario AcroForm (v0.15, Paquete C).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoCampo {
    /// /Tx: campo de texto.
    Texto,
    /// /Btn sin radio ni pushbutton: casilla de verificación.
    Casilla,
    /// /Btn con el bit de radio: grupo de opciones (cada hijo es una
    /// opción con su propio rectángulo).
    Radio,
    /// /Ch con el bit de combo: desplegable.
    Combo,
    /// /Ch sin combo: lista de opciones.
    Lista,
    /// /Btn con el bit de pushbutton: botón de acción (Enviar...): no
    /// tiene valor que convertir, solo se avisa.
    Boton,
}

/// Un campo de formulario AcroForm con su valor y su rectángulo de
/// widget en la página (v0.15, Paquete C).
#[derive(Debug, Clone)]
pub struct CampoFormulario {
    /// Nombre completo del campo (los /T de la cadena de padres
    /// unidos con puntos, p. ej. "Datos.Nombre").
    pub nombre: String,
    pub tipo: TipoCampo,
    /// Valor actual (/V): el texto del campo, "Off" o el estado
    /// activado en casillas/radios, "" si está vacío. En un radio,
    /// el nombre de la opción elegida (o "Off" si ninguna).
    pub valor: String,
    /// Opciones (radio: los estados de sus hijos; combo/lista: /Opt).
    pub opciones: Vec<String>,
    /// Página (1..) donde está el widget.
    pub pagina: u32,
    /// Rectángulo del widget en coordenadas PDF (origen
    /// abajo-izquierda, puntos).
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    /// Tamaño de fuente del campo, del /DA ("... 10 Tf"); None si no
    /// se pudo leer: se estima del alto del rectángulo.
    pub tamano: Option<f32>,
    /// Casilla/radio marcado: el valor no es "Off" (casilla) o el
    /// estado de este hijo es el elegido del grupo (radio).
    pub seleccionado: bool,
}

/// Lee los campos de formulario (/AcroForm /Fields) de un PDF
/// (v0.15, Paquete C). Recorre el árbol de campos: /FT, /V, /T y /Ff
/// se heredan de los padres; cada hoja con rectángulo es un widget
/// (el dict del campo es el propio widget, o sus /Kids lo son). Los
/// nombres y valores se decodifican con `cadena_pdf_a_str` (UTF-16BE
/// con BOM o PDFDocEncoding: LibreOffice escribe los valores en
/// UTF-16BE).
pub fn leer_campos(doc: &Document) -> Vec<CampoFormulario> {
    let mut out: Vec<CampoFormulario> = Vec::new();
    // Página de cada anotación (id de objeto -> nº de página): el
    // widget se encuentra por su id en el /Annots de su página.
    let mut pagina_de_anotacion: HashMap<lopdf::ObjectId, u32> = HashMap::new();
    for (num, id_pagina) in doc.get_pages() {
        if let Ok(dict_pagina) = doc.get_dictionary(id_pagina) {
            if let Some(obj_annots) = dict_get(dict_pagina, b"Annots") {
                if let Some(res) = resolver(doc, obj_annots) {
                    if let Ok(arr) = res.as_array() {
                        for item in arr {
                            if let Ok(id) = item.as_reference() {
                                pagina_de_anotacion.insert(id, num);
                            }
                        }
                    }
                }
            }
        }
    }
    let Some(catalogo) = doc.catalog().ok() else {
        return out;
    };
    let Some(acro) = dict_get(&catalogo, b"AcroForm")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_dict().ok())
        .cloned()
    else {
        return out;
    };
    let Some(campos) = dict_get(&acro, b"Fields")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_array().ok())
        .cloned()
    else {
        return out;
    };
    for item in &campos {
        recorrer_campo(doc, item, "", None, None, None, &pagina_de_anotacion, &mut out);
    }
    out
}

/// Un nodo del árbol de campos: acumula el nombre y los atributos
/// heredados (/FT, /V, /Ff) y emite un CampoFormulario por cada widget
/// (hoja con rectángulo).
#[allow(clippy::too_many_arguments)]
pub(crate) fn recorrer_campo(
    doc: &Document,
    obj: &Object,
    nombre_padre: &str,
    ft_padre: Option<String>,
    valor_padre: Option<String>,
    ff_padre: Option<i64>,
    pagina_de_anotacion: &HashMap<lopdf::ObjectId, u32>,
    out: &mut Vec<CampoFormulario>,
) {
    let Some(id_obj) = obj.as_reference().ok() else {
        return;
    };
    let Some(resuelto) = resolver(doc, obj) else {
        return;
    };
    let Ok(dict) = resuelto.as_dict() else {
        return;
    };
    let ft = dict_get(dict, b"FT")
        .map(nombre_a_str)
        .or(ft_padre.clone());
    let nombre_t = dict_get(dict, b"T").map(cadena_pdf_a_str);
    let nombre = match (nombre_padre.is_empty(), nombre_t) {
        (true, Some(t)) => t,
        (true, None) => String::new(),
        (false, Some(t)) => format!("{}.{}", nombre_padre, t),
        (false, None) => nombre_padre.to_string(),
    };
    let valor = dict_get(dict, b"V")
        .map(valor_campo_a_str)
        .or(valor_padre.clone());
    let ff = dict_get(dict, b"Ff")
        .and_then(|v| v.as_i64().ok())
        .or(ff_padre);
    let tamano = dict_get(dict, b"DA")
        .map(cadena_pdf_a_str)
        .and_then(|da| tamano_de_da(&da));
    // Opciones de un combo/lista: /Opt es una lista de cadenas (o de
    // pares [exportación, visible]).
    let mut opciones: Vec<String> = Vec::new();
    if let Some(obj_opt) = dict_get(dict, b"Opt") {
        if let Some(res) = resolver(doc, obj_opt) {
            if let Ok(arr) = res.as_array() {
                for item in arr {
                    match resolver(doc, item) {
                        Some(o @ Object::String(_, _)) => {
                            opciones.push(cadena_pdf_a_str(o));
                        }
                        Some(Object::Array(par)) => {
                            if let Some(segundo @ Object::String(_, _)) = par.get(1) {
                                opciones.push(cadena_pdf_a_str(segundo));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    let es_widget = dict_get(dict, b"Subtype")
        .map(nombre_a_str)
        .map(|s| s == "Widget")
        .unwrap_or(false)
        || dict_get(dict, b"Rect").is_some();
    if es_widget {
        let rect = dict_get(dict, b"Rect")
            .and_then(|r| resolver(doc, r))
            .and_then(|r| r.as_array().ok())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_float().ok())
                    .collect::<Vec<f32>>()
            });
        let (x0, y0, x1, y1) = match rect {
            Some(r) if r.len() >= 4 => (r[0], r[1], r[2], r[3]),
            _ => (0.0, 0.0, 0.0, 0.0),
        };
        let pagina = pagina_de_anotacion.get(&id_obj).copied().unwrap_or(0);
        let ff_v = ff.unwrap_or(0);
        let tipo = match ft.as_deref() {
            Some("Tx") => TipoCampo::Texto,
            Some("Ch") => {
                if ff_v & 131072 != 0 {
                    TipoCampo::Combo
                } else {
                    TipoCampo::Lista
                }
            }
            Some("Btn") => {
                if ff_v & 65536 != 0 {
                    TipoCampo::Boton
                } else if ff_v & 32768 != 0 {
                    TipoCampo::Radio
                } else {
                    TipoCampo::Casilla
                }
            }
            _ => return, // campo sin tipo conocido: no se convierte
        };
        // Un radio es un grupo: sus hijos son las opciones; el valor
        // del grupo es la opción elegida. Las opciones se recogen de
        // los hijos (su /AS es el nombre del estado).
        let mut opciones_radio: Vec<String> = Vec::new();
        if tipo == TipoCampo::Radio {
            if let Some(obj_kids) = dict_get(dict, b"Kids") {
                if let Some(res) = resolver(doc, obj_kids) {
                    if let Ok(arr) = res.as_array() {
                        for item in arr {
                            if let Some(r) = resolver(doc, item) {
                                if let Ok(d) = r.as_dict() {
                                    if let Some(estado) =
                                        dict_get(d, b"AS").map(nombre_a_str)
                                    {
                                        if estado != "Off" {
                                            opciones_radio.push(estado);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if !opciones_radio.is_empty() {
                opciones = opciones_radio;
            }
        }
        let valor_txt = valor.clone().unwrap_or_default();
        // ¿Este widget está marcado? Casilla: su /V no es "Off".
        // Radio: el /AS de este hijo es el valor elegido del grupo.
        let seleccionado = match tipo {
            TipoCampo::Casilla => valor_txt != "Off",
            TipoCampo::Radio => {
                let estado = dict_get(dict, b"AS").map(nombre_a_str).unwrap_or_default();
                !valor_txt.is_empty() && valor_txt != "Off" && estado == valor_txt
            }
            _ => false,
        };
        out.push(CampoFormulario {
            nombre: nombre.clone(),
            tipo,
            valor: valor_txt,
            opciones,
            pagina,
            x0,
            y0,
            x1,
            y1,
            tamano,
            seleccionado,
        });
    }
    // Hijos: heredan /FT, /V y /Ff (y el nombre acumulado).
    if let Some(obj_kids) = dict_get(dict, b"Kids") {
        if let Some(res) = resolver(doc, obj_kids) {
            if let Ok(arr) = res.as_array() {
                for item in arr {
                    recorrer_campo(
                        doc,
                        item,
                        &nombre,
                        ft.clone(),
                        valor.clone(),
                        ff,
                        pagina_de_anotacion,
                        out,
                    );
                }
            }
        }
    }
}

/// Valor de un campo (/V): cadena (texto, UTF-16BE o PDFDocEncoding)
/// o nombre (casilla/radio: /Off, /Yes...).
pub(crate) fn valor_campo_a_str(obj: &Object) -> String {
    match obj {
        Object::String(_, _) => cadena_pdf_a_str(obj),
        Object::Name(n) => String::from_utf8_lossy(n).into_owned(),
        _ => String::new(),
    }
}

/// Tamaño de fuente de un /DA ("0 0 1 rg /F1 10 Tf" -> 10).
pub(crate) fn tamano_de_da(da: &str) -> Option<f32> {
    let toks: Vec<&str> = da.split_whitespace().collect();
    for (i, t) in toks.iter().enumerate() {
        if *t == "Tf" && i >= 1 {
            if let Ok(n) = toks[i - 1].parse::<f32>() {
                if n > 0.0 && n < 100.0 {
                    return Some(n);
                }
            }
        }
    }
    None
}

/// Visibilidad de las capas de contenido opcional (/OCProperties,
/// v0.15, Paquete C): devuelve (id de OCG -> visible, [(nombre,
/// visible)]). Una capa es visible salvo que esté en /D /OFF, que su
/// /Usage /View /ViewState sea /OFF, que una entrada /AS de vista la
/// apague, o que /D /BaseState sea /OFF y no esté en /D /ON.
pub fn leer_visibilidad_ocg(
    doc: &Document,
) -> (HashMap<lopdf::ObjectId, bool>, Vec<(String, bool)>) {
    let mut mapa: HashMap<lopdf::ObjectId, bool> = HashMap::new();
    let mut lista: Vec<(String, bool)> = Vec::new();
    let Ok(catalogo) = doc.catalog() else {
        return (mapa, lista);
    };
    let Some(ocp) = dict_get(&catalogo, b"OCProperties")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_dict().ok())
        .cloned()
    else {
        return (mapa, lista);
    };
    let d_dict = dict_get(&ocp, b"D")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_dict().ok())
        .cloned();
    let base_off = d_dict
        .as_ref()
        .and_then(|d| dict_get(d, b"BaseState"))
        .map(nombre_a_str)
        .map(|s| s == "OFF")
        .unwrap_or(false);
    let mut apagadas: std::collections::HashSet<lopdf::ObjectId> =
        std::collections::HashSet::new();
    let mut encendidas: std::collections::HashSet<lopdf::ObjectId> =
        std::collections::HashSet::new();
    if let Some(d) = &d_dict {
        let lista_refs = |clave: &[u8]| -> Vec<lopdf::ObjectId> {
            dict_get(d, clave)
                .and_then(|o| resolver(doc, o))
                .and_then(|o| o.as_array().ok())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|o| o.as_reference().ok())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        for id in lista_refs(b"OFF") {
            apagadas.insert(id);
        }
        for id in lista_refs(b"ON") {
            encendidas.insert(id);
        }
        // Entradas de uso (/AS): una entrada de vista (/Category /View)
        // con /ViewState /OFF apaga sus capas.
        if let Some(ases) = dict_get(d, b"AS")
            .and_then(|o| resolver(doc, o))
            .and_then(|o| o.as_array().ok())
        {
            for item in ases {
                if let Some(r) = resolver(doc, item) {
                    if let Ok(ad) = r.as_dict() {
                        let es_vista = dict_get(ad, b"Category")
                            .and_then(|c| resolver(doc, c))
                            .and_then(|c| c.as_array().ok())
                            .map(|a| {
                                a.iter().any(|x| nombre_a_str(x) == "View")
                            })
                            .unwrap_or(false);
                        let estado_off = dict_get(ad, b"ViewState")
                            .map(nombre_a_str)
                            .map(|s| s == "OFF")
                            .unwrap_or(false);
                        if es_vista && estado_off {
                            // Las capas de la entrada están en su /OCGs.
                            if let Some(ocgs) = dict_get(ad, b"OCGs")
                                .and_then(|o| resolver(doc, o))
                                .and_then(|o| o.as_array().ok())
                            {
                                for o in ocgs {
                                    if let Ok(id) = o.as_reference() {
                                        apagadas.insert(id);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some(ocgs) = dict_get(&ocp, b"OCGs")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_array().ok())
    {
        for item in ocgs {
            if let Ok(id) = item.as_reference() {
                if let Some(r) = resolver(doc, item) {
                    if let Ok(d) = r.as_dict() {
                        let nombre = dict_get(d, b"Name")
                            .map(cadena_pdf_a_str)
                            .unwrap_or_default();
                        let uso_off = dict_get(d, b"Usage")
                            .and_then(|o| resolver(doc, o))
                            .and_then(|o| o.as_dict().ok())
                            .and_then(|u| dict_get(u, b"View"))
                            .and_then(|o| resolver(doc, o))
                            .and_then(|o| o.as_dict().ok())
                            .and_then(|v| dict_get(v, b"ViewState"))
                            .map(nombre_a_str)
                            .map(|s| s == "OFF")
                            .unwrap_or(false);
                        let visible = if base_off {
                            encendidas.contains(&id)
                        } else {
                            !apagadas.contains(&id) && !uso_off
                        };
                        mapa.insert(id, visible);
                        lista.push((nombre, visible));
                    }
                }
            }
        }
    }
    (mapa, lista)
}

/// Visibilidad de un diccionario de pertenencia /OCMD (v0.15): /OCGs
/// con /P AllOn (todas visibles), AnyOn (alguna visible), AllOff
/// (todas ocultas) o AnyOff (alguna oculta). Sin /P, AllOn. Con /VE
/// (expresión de visibilidad) no se evalúa: se deja visible para no
/// ocultar contenido que no se puede decidir. Las referencias que no
/// están en el mapa se toman como visibles.
pub(crate) fn evaluar_ocmd(
    dict: &Dictionary,
    doc: &Document,
    ocg_visible: &HashMap<lopdf::ObjectId, bool>,
) -> bool {
    if dict_get(dict, b"VE").is_some() {
        return true;
    }
    let mut ids: Vec<lopdf::ObjectId> = Vec::new();
    if let Some(ocgs) = dict_get(dict, b"OCGs")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_array().ok())
    {
        for o in ocgs {
            if let Ok(id) = o.as_reference() {
                ids.push(id);
            }
        }
    }
    if ids.is_empty() {
        return true;
    }
    let vis = |id: &lopdf::ObjectId| ocg_visible.get(id).copied().unwrap_or(true);
    match dict_get(dict, b"P").map(nombre_a_str).as_deref() {
        Some("AnyOn") => ids.iter().any(vis),
        Some("AllOff") => ids.iter().all(|id| !vis(id)),
        Some("AnyOff") => ids.iter().any(|id| !vis(id)),
        _ => ids.iter().all(vis), // AllOn (y el defecto)
    }
}

/// Un archivo adjunto del PDF (EmbeddedFiles o /AF, v0.15, Paquete C).
#[derive(Debug, Clone)]
pub struct AdjuntoPdf {
    /// Nombre del archivo tal como viene en el Filespec (/UF o /F).
    pub nombre: String,
    /// Tamaño en bytes de los datos extraídos.
    pub tamano: usize,
    /// Contenido del stream incrustado (descomprimido).
    pub datos: Vec<u8>,
}

/// Lee los archivos adjuntos del PDF (v0.15, Paquete C): el árbol de
/// nombres /Names /EmbeddedFiles (con /Kids recursivo) y los archivos
/// asociados /AF del catálogo. Cada Filespec aporta su nombre (/UF o
/// /F) y su stream (/EF /UF o /EF /F).
pub fn leer_adjuntos(doc: &Document) -> Vec<AdjuntoPdf> {
    let mut out: Vec<AdjuntoPdf> = Vec::new();
    let Ok(catalogo) = doc.catalog() else {
        return out;
    };
    if let Some(nombres) = dict_get(&catalogo, b"Names")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_dict().ok())
        .cloned()
    {
        if let Some(ef) = dict_get(&nombres, b"EmbeddedFiles")
            .and_then(|o| resolver(doc, o))
            .and_then(|o| o.as_dict().ok())
            .cloned()
        {
            leer_arbol_adjuntos(doc, &ef, &mut out);
        }
    }
    if let Some(af) = dict_get(&catalogo, b"AF")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_array().ok())
    {
        for item in af {
            if let Some(r) = resolver(doc, item) {
                if let Ok(d) = r.as_dict() {
                    adjunto_de_filespec(doc, d, &mut out);
                }
            }
        }
    }
    out
}

/// Recorre un nodo del árbol de nombres de adjuntos: pares
/// (nombre, Filespec) de /Names y subnodos de /Kids.
pub(crate) fn leer_arbol_adjuntos(doc: &Document, nodo: &Dictionary, out: &mut Vec<AdjuntoPdf>) {
    if let Some(nombres) = dict_get(nodo, b"Names")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_array().ok())
    {
        let mut i = 0;
        while i + 1 < nombres.len() {
            if let Some(r) = resolver(doc, &nombres[i + 1]) {
                if let Ok(d) = r.as_dict() {
                    adjunto_de_filespec(doc, d, out);
                }
            }
            i += 2;
        }
    }
    if let Some(hijos) = dict_get(nodo, b"Kids")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_array().ok())
    {
        for h in hijos {
            if let Some(r) = resolver(doc, h) {
                if let Ok(d) = r.as_dict() {
                    leer_arbol_adjuntos(doc, &d, out);
                }
            }
        }
    }
}

/// Un Filespec -> un AdjuntoPdf (si trae stream en /EF).
pub(crate) fn adjunto_de_filespec(doc: &Document, d: &Dictionary, out: &mut Vec<AdjuntoPdf>) {
    let nombre = dict_get(d, b"UF")
        .or_else(|| dict_get(d, b"F"))
        .map(cadena_pdf_a_str)
        .unwrap_or_default();
    let Some(ef) = dict_get(d, b"EF")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_dict().ok())
        .cloned()
    else {
        return;
    };
    let Some(ref_stream) = dict_get(&ef, b"UF").or_else(|| dict_get(&ef, b"F")) else {
        return;
    };
    let Some(obj) = resolver(doc, ref_stream) else {
        return;
    };
    let Ok(stream) = obj.as_stream() else {
        return;
    };
    let datos = descomprimir_stream(stream);
    let nombre = if nombre.is_empty() {
        "adjunto".to_string()
    } else {
        nombre
    };
    let tamano = datos.len();
    out.push(AdjuntoPdf {
        nombre,
        tamano,
        datos,
    });
}

/// Destinos con nombre del PDF (v0.15, Paquete C): nombre -> nº de
/// página (1..N). Lee /Dests del catálogo (dict nombre -> destino) y
/// el árbol de nombres /Names /Dests (pares nombre/destino y /Kids).
/// Un destino es un array cuya primera entrada es la página (referencia
/// a su objeto, o nº de página 0-based en los archivos viejos) o un
/// dict con /D.
pub fn leer_destinos(
    doc: &Document,
    paginas_por_id: &HashMap<lopdf::ObjectId, u32>,
) -> HashMap<String, u32> {
    let mut out: HashMap<String, u32> = HashMap::new();
    let Ok(catalogo) = doc.catalog() else {
        return out;
    };
    if let Some(dests) = dict_get(&catalogo, b"Dests")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_dict().ok())
        .cloned()
    {
        for (nombre, obj_dest) in dests.iter() {
            let nombre = String::from_utf8_lossy(nombre).into_owned();
            if let Some(p) = resolver_destino(doc, obj_dest, paginas_por_id, &out) {
                out.insert(nombre, p);
            }
        }
    }
    if let Some(nombres) = dict_get(&catalogo, b"Names")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_dict().ok())
        .cloned()
    {
        if let Some(dests) = dict_get(&nombres, b"Dests")
            .and_then(|o| resolver(doc, o))
            .and_then(|o| o.as_dict().ok())
            .cloned()
        {
            leer_arbol_destinos(doc, &dests, paginas_por_id, &mut out);
        }
    }
    out
}

/// Índice de marcadores del PDF (/Outlines, v0.75 R72): recorre
/// el árbol /First//Next//First en orden de lectura y devuelve
/// (título, página destino, nivel). Sin /Outlines, vacío. Un
/// marcador cuyo destino no se resuelve se salta, no se inventa.
pub fn leer_indice_marcadores(
    doc: &Document,
    paginas_por_id: &HashMap<lopdf::ObjectId, u32>,
    destinos: &HashMap<String, u32>,
) -> Vec<(String, u32, u32)> {
    fn recorrer(
        doc: &Document,
        mut nodo: Option<lopdf::Dictionary>,
        nivel: u32,
        paginas_por_id: &HashMap<lopdf::ObjectId, u32>,
        destinos: &HashMap<String, u32>,
        out: &mut Vec<(String, u32, u32)>,
        vistos: &mut std::collections::HashSet<lopdf::ObjectId>,
    ) {
        while let Some(d) = nodo {
            if out.len() >= 1000 || nivel > 10 {
                return;
            }
            let titulo = dict_get(&d, b"Title")
                .and_then(|o| resolver(doc, o))
                .map(|o| cadena_pdf_a_str(&o))
                .unwrap_or_default();
            let pagina = dict_get(&d, b"Dest")
                .and_then(|o| resolver_destino(doc, o, paginas_por_id, destinos))
                .or_else(|| {
                    dict_get(&d, b"A")
                        .and_then(|o| resolver(doc, o))
                        .and_then(|o| o.as_dict().ok().cloned())
                        .and_then(|a| {
                            dict_get(&a, b"D").and_then(|o| {
                                resolver_destino(doc, o, paginas_por_id, destinos)
                            })
                        })
                });
            if !titulo.trim().is_empty() {
                if let Some(pg) = pagina {
                    out.push((titulo.trim().to_string(), pg, nivel));
                }
            }
            if let Some(hijo) = dict_get(&d, b"First") {
                if let Object::Reference(id) = hijo {
                    if vistos.insert(*id) {
                        let hijo_dict = resolver(doc, hijo)
                            .and_then(|o| o.as_dict().ok().cloned());
                        recorrer(doc, hijo_dict, nivel + 1, paginas_por_id, destinos, out, vistos);
                    }
                }
            }
            nodo = match dict_get(&d, b"Next") {
                Some(Object::Reference(id)) if vistos.insert(*id) => {
                    resolver(doc, &Object::Reference(*id))
                        .and_then(|o| o.as_dict().ok().cloned())
                }
                _ => None,
            };
        }
    }
    let mut out = Vec::new();
    let Ok(catalogo) = doc.catalog() else {
        return out;
    };
    let Some(outlines) = dict_get(&catalogo, b"Outlines")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_dict().ok().cloned())
    else {
        return out;
    };
    let primero = dict_get(&outlines, b"First")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_dict().ok().cloned());
    recorrer(
        doc,
        primero,
        1,
        paginas_por_id,
        destinos,
        &mut out,
        &mut Default::default(),
    );
    out
}

/// Resuelve un destino (/Dest, /D de una acción GoTo, o entrada de
/// /Dests) a su nº de página (1..N). `destinos` es el mapa de nombres
/// ya leído (para los destinos por nombre).
pub(crate) fn resolver_destino(
    doc: &Document,
    obj: &Object,
    paginas_por_id: &HashMap<lopdf::ObjectId, u32>,
    destinos: &HashMap<String, u32>,
) -> Option<u32> {
    match obj {
        Object::Reference(_) => {
            let r = resolver(doc, obj)?;
            resolver_destino(doc, &r, paginas_por_id, destinos)
        }
        // Destino por nombre: /Dest (nombre) o /D (cadena).
        Object::Name(n) => destinos
            .get(&String::from_utf8_lossy(n).into_owned())
            .copied(),
        Object::String(_, _) => {
            let nombre = cadena_pdf_a_str(obj);
            destinos.get(&nombre).copied()
        }
        Object::Array(arr) => {
            let primero = arr.first()?;
            match primero {
                Object::Reference(id) => paginas_por_id.get(id).copied(),
                Object::Integer(n) => {
                    // Nº de página 0-based (destinos explícitos viejos).
                    if *n >= 0 {
                        Some((*n as u32) + 1)
                    } else {
                        None
                    }
                }
                _ => None,
            }
        }
        Object::Dictionary(d) => {
            let inner = dict_get(d, b"D")?;
            resolver_destino(doc, inner, paginas_por_id, destinos)
        }
        _ => None,
    }
}

/// Recorre un nodo del árbol de nombres de destinos.
pub(crate) fn leer_arbol_destinos(
    doc: &Document,
    nodo: &Dictionary,
    paginas_por_id: &HashMap<lopdf::ObjectId, u32>,
    out: &mut HashMap<String, u32>,
) {
    if let Some(nombres) = dict_get(nodo, b"Names")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_array().ok())
    {
        let mut i = 0;
        while i + 1 < nombres.len() {
            let nombre = cadena_pdf_a_str(&nombres[i]);
            if let Some(p) =
                resolver_destino(doc, &nombres[i + 1], paginas_por_id, out)
            {
                out.insert(nombre, p);
            }
            i += 2;
        }
    }
    if let Some(hijos) = dict_get(nodo, b"Kids")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_array().ok())
    {
        for h in hijos {
            if let Some(r) = resolver(doc, h) {
                if let Ok(d) = r.as_dict() {
                    leer_arbol_destinos(doc, &d, paginas_por_id, out);
                }
            }
        }
    }
}


/// ¿Trae el PDF JavaScript? (v0.18, aviso en el reporte: el código
/// no se convierte y nunca se ejecuta). Se busca en tres sitios: el
/// árbol de nombres /Names /JavaScript del catálogo (JS a nivel de
/// documento), la acción de apertura /OpenAction con /S /JavaScript,
/// y cualquier diccionario de acción del documento con
/// /S /JavaScript (botones, campos, /AA...).
pub(crate) fn detectar_javascript(doc: &Document) -> bool {
    if let Ok(catalogo) = doc.catalog() {
        if let Ok(nombres) = catalogo.get(b"Names") {
            if let Ok(dict_n) = nombres.as_dict() {
                if dict_n.get(b"JavaScript").is_ok() {
                    return true;
                }
            }
        }
        if let Ok(apertura) = catalogo.get(b"OpenAction") {
            if let Ok(dict_a) = apertura.as_dict() {
                if dict_a
                    .get(b"S")
                    .map(nombre_a_str)
                    .unwrap_or_default()
                    == "JavaScript"
                {
                    return true;
                }
            }
        }
    }
    for objeto in doc.objects.values() {
        if contiene_javascript(objeto) {
            return true;
        }
    }
    false
}

/// ¿Contiene este objeto (o algo anidado en él) una acción
/// /S /JavaScript? Recorre diccionarios y arreglos: las acciones
/// suelen ir anidadas (p. ej. /A << /S /JavaScript ... >> dentro de
/// una anotación) y no como objeto propio.
pub(crate) fn contiene_javascript(obj: &Object) -> bool {
    match obj {
        Object::Dictionary(d) => {
            if d.get(b"S").map(nombre_a_str).unwrap_or_default() == "JavaScript" {
                return true;
            }
            d.iter().any(|(_, v)| contiene_javascript(v))
        }
        Object::Array(arr) => arr.iter().any(contiene_javascript),
        Object::Stream(s) => contiene_javascript(&Object::Dictionary(s.dict.clone())),
        _ => false,
    }
}

/// Un rango de /PageLabels (v0.18, pgNumType): desde `pagina`
/// (1-based) las páginas se etiquetan con `estilo` (/S: "D"
/// decimal, "R"/"r" romano, "A"/"a" letra; "" = decimal) empezando
/// en `inicio` (/St, 1 por defecto), con el prefijo `prefijo` (/P).
/// `etiqueta` es la etiqueta ya formateada de la primera página del
/// rango, para el reporte.
#[derive(Debug, Clone)]
pub struct RangoEtiqueta {
    pub pagina: u32,
    pub etiqueta: String,
    pub estilo: String,
    pub inicio: u32,
    pub prefijo: String,
}

/// Etiquetas de página del PDF (v0.15, Paquete C): /PageLabels
/// /Nums es una lista de pares (índice de página 0-based, dict con
/// /S estilo, /P prefijo y /St nº inicial). Devuelve, por rango,
/// (nº de página 1-based donde empieza, etiqueta de esa página).
/// Word no tiene etiquetas por rango como el PDF (su equivalente es
/// el formato de número por sección, que el motor no fuerza para no
/// cambiar la paginación): las etiquetas se leen y se reportan, y su
/// conversión a pgNumType queda pendiente.
pub fn leer_etiquetas_pagina(doc: &Document) -> Vec<RangoEtiqueta> {
    let mut out: Vec<RangoEtiqueta> = Vec::new();
    let Ok(catalogo) = doc.catalog() else {
        return out;
    };
    let Some(nums) = dict_get(&catalogo, b"PageLabels")
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_dict().ok())
        .and_then(|d| dict_get(d, b"Nums"))
        .and_then(|o| resolver(doc, o))
        .and_then(|o| o.as_array().ok())
    else {
        return out;
    };
    let mut i = 0;
    while i + 1 < nums.len() {
        let indice = match nums[i].as_float() {
            Ok(v) => v as u32,
            Err(_) => {
                i += 2;
                continue;
            }
        };
        if let Some(r) = resolver(doc, &nums[i + 1]) {
            if let Ok(d) = r.as_dict() {
                let estilo = dict_get(d, b"S").map(nombre_a_str).unwrap_or_default();
                let prefijo = dict_get(d, b"P")
                    .map(cadena_pdf_a_str)
                    .unwrap_or_default();
                let inicio = dict_get(d, b"St")
                    .and_then(|o| o.as_float().ok())
                    .map(|v| v as u32)
                    .unwrap_or(1);
                let numero = match estilo.as_str() {
                    "R" => a_romano(inicio, true),
                    "r" => a_romano(inicio, false),
                    "A" => a_alfabetico(inicio, true),
                    "a" => a_alfabetico(inicio, false),
                    _ => inicio.to_string(),
                };
                out.push(RangoEtiqueta {
                    pagina: indice + 1,
                    etiqueta: format!("{}{}", prefijo, numero),
                    estilo,
                    inicio,
                    prefijo,
                });
            }
        }
        i += 2;
    }
    out
}

/// Metadatos del PDF (v0.17, Paquete D): /Info del trailer y el
/// stream /Metadata (XMP). XMP manda; /Info es la reserva. Van a las
/// propiedades del .docx (core.xml).
#[derive(Debug, Clone, Default)]
pub struct MetadatosPdf {
    pub titulo: Option<String>,
    pub autor: Option<String>,
    pub asunto: Option<String>,
    pub palabras_clave: Option<String>,
    /// Herramienta que creó el PDF (xmp:CreatorTool o /Creator).
    pub creador: Option<String>,
    pub productor: Option<String>,
    /// Fechas en ISO 8601.
    pub fecha_creacion: Option<String>,
    pub fecha_modificacion: Option<String>,
}

/// Lee los campos de un paquete XMP (RDF/XML) con quick-xml y los
/// vuelca en `meta` sin pisar lo que ya trae (XMP manda sobre /Info,
/// así que se llama después de leer /Info... y aquí se escribe solo
/// lo que /Info no trajo: el orden de llamada lo decide
/// `leer_metadatos`). Los valores con varios idiomas toman el primero
/// (suele ser x-default).
pub(crate) fn leer_xmp(datos: &[u8], meta: &mut MetadatosPdf) {
    use quick_xml::events::Event;
    use quick_xml::Reader;
    let mut lector = Reader::from_reader(Cursor::new(datos));
    lector.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut pila: Vec<String> = Vec::new();
    let mut creadores: Vec<String> = Vec::new();
    let mut temas: Vec<String> = Vec::new();
    let mut titulo_xmp: Option<String> = None;
    let mut descripcion_xmp: Option<String> = None;
    loop {
        match lector.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                pila.push(String::from_utf8_lossy(e.name().as_ref()).into_owned());
            }
            Ok(Event::End(_)) => {
                pila.pop();
            }
            Ok(Event::Text(ref e)) => {
                let texto = match e.unescape() {
                    Ok(t) => t.into_owned(),
                    Err(_) => continue,
                };
                let texto = texto.trim();
                if texto.is_empty() {
                    continue;
                }
                let ultimo = pila.last().map(|s| s.as_str()).unwrap_or("");
                let dentro = |nombre: &str| pila.iter().any(|p| p == nombre);
                if dentro("dc:title") && (ultimo == "rdf:li" || ultimo == "dc:title") {
                    if titulo_xmp.is_none() {
                        titulo_xmp = Some(texto.to_string());
                    }
                } else if dentro("dc:creator")
                    && (ultimo == "rdf:li" || ultimo == "dc:creator")
                {
                    creadores.push(texto.to_string());
                } else if dentro("dc:description")
                    && (ultimo == "rdf:li" || ultimo == "dc:description")
                {
                    if descripcion_xmp.is_none() {
                        descripcion_xmp = Some(texto.to_string());
                    }
                } else if dentro("dc:subject")
                    && (ultimo == "rdf:li" || ultimo == "dc:subject")
                {
                    temas.push(texto.to_string());
                } else if ultimo == "xmp:CreatorTool" {
                    // XMP manda sobre /Info: se pisa.
                    meta.creador = Some(texto.to_string());
                } else if ultimo == "xmp:CreateDate" {
                    meta.fecha_creacion = Some(texto.to_string());
                } else if ultimo == "xmp:ModifyDate" {
                    meta.fecha_modificacion = Some(texto.to_string());
                } else if ultimo == "pdf:Producer" {
                    meta.productor = Some(texto.to_string());
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        buf.clear();
    }
    // XMP manda sobre /Info: se pisa lo que haya.
    if let Some(t) = titulo_xmp {
        meta.titulo = Some(t);
    }
    if let Some(t) = descripcion_xmp {
        meta.asunto = Some(t);
    }
    if !creadores.is_empty() {
        meta.autor = Some(creadores.join(", "));
    }
    if !temas.is_empty() {
        meta.palabras_clave = Some(temas.join(", "));
    }
}

/// Metadatos del PDF: primero /Info del trailer y encima el XMP del
/// stream /Metadata del catálogo (XMP manda; /Info es la reserva).
pub(crate) fn leer_metadatos(doc: &Document) -> MetadatosPdf {
    let mut meta = MetadatosPdf::default();
    if let Ok(info) = doc.trailer.get(b"Info") {
        if let Some(res) = resolver(doc, info) {
            if let Ok(d) = res.as_dict() {
                let campo = |clave: &[u8]| -> Option<String> {
                    dict_get(d, clave)
                        .map(cadena_pdf_a_str)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                };
                if meta.titulo.is_none() {
                    meta.titulo = campo(b"Title");
                }
                if meta.autor.is_none() {
                    meta.autor = campo(b"Author");
                }
                if meta.asunto.is_none() {
                    meta.asunto = campo(b"Subject");
                }
                if meta.palabras_clave.is_none() {
                    meta.palabras_clave = campo(b"Keywords");
                }
                if meta.creador.is_none() {
                    meta.creador = campo(b"Creator");
                }
                if meta.productor.is_none() {
                    meta.productor = campo(b"Producer");
                }
                if meta.fecha_creacion.is_none() {
                    if let Some(obj_f) = dict_get(d, b"CreationDate") {
                        let iso = fecha_pdf_a_iso(obj_f);
                        if !iso.is_empty() {
                            meta.fecha_creacion = Some(iso);
                        }
                    }
                }
                if meta.fecha_modificacion.is_none() {
                    if let Some(obj_f) = dict_get(d, b"ModDate") {
                        let iso = fecha_pdf_a_iso(obj_f);
                        if !iso.is_empty() {
                            meta.fecha_modificacion = Some(iso);
                        }
                    }
                }
            }
        }
    }
    // XMP: el stream /Metadata del catálogo.
    if let Ok(catalogo) = doc.catalog() {
        if let Some(obj_m) = dict_get(&catalogo, b"Metadata") {
            if let Some(res_m) = resolver(doc, obj_m) {
                if let Ok(stream) = res_m.as_stream() {
                    let datos = descomprimir_stream(stream);
                    leer_xmp(&datos, &mut meta);
                }
            }
        }
    }
    meta
}

/// Nº a romano (1..=3999, v0.15): para las etiquetas /PageLabels.
pub(crate) fn a_romano(mut n: u32, mayusculas: bool) -> String {
    if n == 0 || n > 3999 {
        return n.to_string();
    }
    let pares = [
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"),
        (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    let mut s = String::new();
    for (v, r) in pares {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    if mayusculas {
        s
    } else {
        s.to_lowercase()
    }
}

/// Nº a alfabético (1=a, 27=aa, v0.15): para las etiquetas /PageLabels.
pub(crate) fn a_alfabetico(mut n: u32, mayusculas: bool) -> String {
    if n == 0 {
        return "0".to_string();
    }
    let mut s = String::new();
    while n > 0 {
        n -= 1;
        let c = ((n % 26) as u8 + b'a') as char;
        s.insert(0, c);
        n /= 26;
    }
    if mayusculas {
        s.to_uppercase()
    } else {
        s
    }
}
