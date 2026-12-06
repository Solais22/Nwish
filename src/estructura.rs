//! Árbol de estructura de un PDF etiquetado (v0.14, Paquete B).
//!
//! Un PDF etiquetado trae, además del contenido dibujado, un árbol que
//! dice qué es cada cosa: qué texto es un título (H1/H2/H3), qué es un
//! párrafo, qué es una tabla o una figura, en qué orden se lee y qué
//! descripción tiene cada imagen (/Alt). Ese árbol es la única fuente
//! fiable del orden lógico del documento: el orden en que el PDF dibuja
//! el texto no tiene por qué ser el orden en que se lee (páginas giradas,
//! columnas, recuadros).
//!
//! Se lee el /StructTreeRoot del catálogo y se recorre su /K en
//! profundidad, resolviendo los roles personalizados con /RoleMap. Cada
//! MCID (identificador de contenido marcado) queda asociado a la página
//! y al rol del bloque que lo contiene, con su número de orden en el
//! documento. Los PDF sin etiquetar no traen /StructTreeRoot y devuelven
//! `None`: en ese caso la conversión sigue exactamente como antes.

use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::{HashMap, HashSet};

/// Rol de un bloque de estructura (lo que el autor dijo que es).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RolEstructura {
    H1,
    H2,
    H3,
    /// /Title (título del documento, no de sección).
    Titulo,
    /// Párrafo normal.
    Parrafo,
    /// Figura (imagen o dibujo).
    Figura,
    /// Tabla.
    Tabla,
    /// Pie de figura o de tabla.
    Caption,
    /// Cita en bloque.
    Cita,
    /// Lista (o uno de sus elementos).
    Lista,
    /// Sin rol de bloque: contenedor (Document, Sect, Div), en línea
    /// (Span, Link, Em) u otro rol que no define el tipo de bloque.
    #[default]
    Otro,
}

impl RolEstructura {
    /// True si el rol define el tipo de bloque (y por tanto el estilo
    /// del párrafo que se escribe en el Word).
    pub fn es_bloque(self) -> bool {
        !matches!(self, RolEstructura::Otro)
    }
}

/// Un elemento del árbol, tal como lo ve un fragmento de texto o una
/// imagen: el rol del bloque que lo contiene, su orden en el documento
/// y, para figuras, su descripción.
#[derive(Debug, Clone, Default)]
pub struct ElementoEstructura {
    pub rol: RolEstructura,
    /// Texto alternativo de la figura (/Alt), si lo trae.
    pub alt: Option<String>,
    /// Idioma del elemento (/Lang), si lo trae.
    pub lang: Option<String>,
    /// Posición en el recorrido del árbol (0, 1, 2...): el orden de
    /// lectura lógico del documento.
    pub orden: usize,
}

/// Resultado de leer el árbol de estructura de un PDF etiquetado.
#[derive(Debug, Default)]
pub struct EstructuraPdf {
    /// (nº de página, MCID) -> elemento que lo contiene.
    pub por_mcid: HashMap<(u32, u32), ElementoEstructura>,
    /// Id de objeto (XObject de imagen o anotación) -> elemento que lo
    /// contiene, para los OBJR del árbol (las figuras apuntan a su
    /// imagen con /Obj, no con MCID).
    pub por_objeto: HashMap<ObjectId, ElementoEstructura>,
    /// Idioma mayoritario del contenido (/Lang de los elementos; si
    /// ninguno lo trae, el /Lang del catálogo).
    pub idioma: Option<String>,
    /// Elementos de estructura registrados (MCID + OBJR).
    pub elementos: usize,
}

/// Resuelve una referencia a su objeto, o devuelve el objeto mismo.
fn resolver<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a Object> {
    match obj {
        Object::Reference(id) => doc.get_object(*id).ok(),
        otro => Some(otro),
    }
}

fn dict_de<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a Dictionary> {
    resolver(doc, obj)?.as_dict().ok()
}

/// Nombre (/S, /Type...) de un diccionario, ya resuelto.
fn nombre_de(doc: &Document, dict: &Dictionary, clave: &[u8]) -> Option<String> {
    let obj = dict.get(clave).ok()?;
    let res = resolver(doc, obj)?;
    res.as_name().ok().map(|n| String::from_utf8_lossy(n).into_owned())
}

/// Cadena (/Alt, /Lang...) de un diccionario: vale literal (texto) o
/// nombre; los escapes PDF de las literales se dejan como están salvo
/// los paréntesis, que lopdf ya resolvió al leer.
fn cadena_de(doc: &Document, dict: &Dictionary, clave: &[u8]) -> Option<String> {
    let obj = dict.get(clave).ok()?;
    let res = resolver(doc, obj)?;
    if let Ok(bs) = res.as_str() {
        return Some(String::from_utf8_lossy(bs).into_owned());
    }
    res.as_name()
        .ok()
        .map(|n| String::from_utf8_lossy(n).into_owned())
}

fn entero_de(doc: &Document, dict: &Dictionary, clave: &[u8]) -> Option<i64> {
    let obj = dict.get(clave).ok()?;
    resolver(doc, obj)?.as_i64().ok()
}

/// Nº de página de un /Pg (referencia al diccionario de la página).
fn pagina_de(dict: &Dictionary, paginas_por_id: &HashMap<ObjectId, u32>) -> Option<u32> {
    let obj = dict.get(b"Pg").ok()?;
    let id = match obj {
        Object::Reference(id) => *id,
        _ => return None,
    };
    paginas_por_id.get(&id).copied()
}

/// Resuelve un rol con el /RoleMap (un nivel, con tope por si el mapa
/// tiene ciclos) y lo convierte a RolEstructura.
fn rol_desde_nombre(nombre: &str, mapa_roles: &HashMap<String, String>) -> RolEstructura {
    let mut actual = nombre;
    let mut visto: HashSet<&str> = HashSet::new();
    for _ in 0..4 {
        if !visto.insert(actual) {
            break;
        }
        match mapa_roles.get(actual) {
            Some(m) => actual = m,
            None => break,
        }
    }
    match actual {
        "H1" => RolEstructura::H1,
        "H2" => RolEstructura::H2,
        "H3" | "H4" | "H5" | "H6" => RolEstructura::H3,
        "Title" => RolEstructura::Titulo,
        "P" => RolEstructura::Parrafo,
        "Figure" | "Fig" => RolEstructura::Figura,
        "Table" => RolEstructura::Tabla,
        "Caption" => RolEstructura::Caption,
        "BlockQuote" | "Quote" => RolEstructura::Cita,
        "L" | "LI" | "Lbl" | "LBody" => RolEstructura::Lista,
        _ => RolEstructura::Otro,
    }
}

/// Contexto que se hereda al bajar por el árbol: el rol de bloque más
/// cercano, la página, el idioma y la descripción de la figura.
#[derive(Debug, Clone, Default)]
struct Contexto {
    rol: RolEstructura,
    pg: Option<u32>,
    lang: Option<String>,
    alt: Option<String>,
}

struct Caminante<'a> {
    doc: &'a Document,
    paginas_por_id: &'a HashMap<ObjectId, u32>,
    mapa_roles: HashMap<String, String>,
    por_mcid: HashMap<(u32, u32), ElementoEstructura>,
    por_objeto: HashMap<ObjectId, ElementoEstructura>,
    visitados: HashSet<ObjectId>,
    orden: usize,
    langs: HashMap<String, usize>,
}

impl<'a> Caminante<'a> {
    /// Registra un MCID con el contexto vigente.
    fn registrar_mcid(&mut self, pg: u32, mcid: u32, ctx: &Contexto) {
        let alt = if ctx.rol == RolEstructura::Figura {
            ctx.alt.clone()
        } else {
            None
        };
        if let Some(l) = &ctx.lang {
            *self.langs.entry(l.clone()).or_insert(0) += 1;
        }
        self.por_mcid.entry((pg, mcid)).or_insert(ElementoEstructura {
            rol: ctx.rol,
            alt,
            lang: ctx.lang.clone(),
            orden: self.orden,
        });
        self.orden += 1;
    }

    /// Registra un OBJR (una figura que apunta a su imagen con /Obj).
    fn registrar_objeto(&mut self, id: ObjectId, ctx: &Contexto) {
        let alt = if ctx.rol == RolEstructura::Figura {
            ctx.alt.clone()
        } else {
            None
        };
        if let Some(l) = &ctx.lang {
            *self.langs.entry(l.clone()).or_insert(0) += 1;
        }
        self.por_objeto.entry(id).or_insert(ElementoEstructura {
            rol: ctx.rol,
            alt,
            lang: ctx.lang.clone(),
            orden: self.orden,
        });
        self.orden += 1;
    }

    /// Recorre un valor de /K (entero, diccionario, referencia o
    /// arreglo) con el contexto vigente.
    fn caminar_k(&mut self, obj: &Object, ctx: &Contexto, profundidad: usize) {
        if profundidad > 128 {
            return;
        }
        match obj {
            Object::Integer(n) => {
                if let Some(pg) = ctx.pg {
                    if *n >= 0 && *n <= u32::MAX as i64 {
                        self.registrar_mcid(pg, *n as u32, ctx);
                    }
                }
            }
            Object::Reference(id) => {
                if !self.visitados.insert(*id) {
                    return;
                }
                if let Ok(res) = self.doc.get_object(*id) {
                    self.caminar_k(res, ctx, profundidad + 1);
                }
            }
            Object::Array(items) => {
                for item in items {
                    self.caminar_k(item, ctx, profundidad + 1);
                }
            }
            _ => {
                if let Some(dict) = dict_de(self.doc, obj) {
                    self.caminar_dict(dict, ctx, profundidad);
                }
            }
        }
    }

    /// Recorre un diccionario del árbol: StructElem, MCR u OBJR.
    fn caminar_dict(&mut self, dict: &Dictionary, ctx: &Contexto, profundidad: usize) {
        if profundidad > 128 {
            return;
        }
        let tipo = nombre_de(self.doc, dict, b"Type");
        // MCR: contenido marcado de una página (<< /Type /MCR /Pg .. /MCID n >>)
        // o, en algunos productores, un diccionario sin /Type pero con /MCID.
        let es_mcr = tipo.as_deref() == Some("MCR")
            || (tipo.is_none() && dict.get(b"MCID").is_ok() && dict.get(b"S").is_err());
        if es_mcr {
            let pg = pagina_de(dict, self.paginas_por_id).or(ctx.pg);
            if let (Some(pg), Some(mcid)) = (pg, entero_de(self.doc, dict, b"MCID")) {
                if mcid >= 0 && mcid <= u32::MAX as i64 {
                    self.registrar_mcid(pg, mcid as u32, ctx);
                }
            }
            return;
        }
        // OBJR: referencia a un objeto (la imagen de una figura).
        if tipo.as_deref() == Some("OBJR") {
            if let Ok(obj) = dict.get(b"Obj") {
                if let Object::Reference(id) = obj {
                    self.registrar_objeto(*id, ctx);
                }
            }
            return;
        }
        // StructElem (o diccionario con /S o /K): hereda y actualiza el
        // contexto, y recorre su /K.
        let mut nuevo = ctx.clone();
        if let Some(nombre) = nombre_de(self.doc, dict, b"S") {
            let rol = rol_desde_nombre(&nombre, &self.mapa_roles);
            if rol.es_bloque() {
                nuevo.rol = rol;
            }
        }
        if let Some(pg) = pagina_de(dict, self.paginas_por_id) {
            nuevo.pg = Some(pg);
        }
        if let Some(lang) = cadena_de(self.doc, dict, b"Lang") {
            nuevo.lang = Some(lang);
        }
        if let Some(alt) = cadena_de(self.doc, dict, b"Alt") {
            nuevo.alt = Some(alt);
        }
        if let Ok(k) = dict.get(b"K") {
            self.caminar_k(k, &nuevo, profundidad + 1);
        }
    }
}

/// Lee el árbol de estructura de un PDF etiquetado. Devuelve `None` si
/// el PDF no trae /StructTreeRoot (no está etiquetado).
pub fn leer_estructura(
    doc: &Document,
    paginas_por_id: &HashMap<ObjectId, u32>,
) -> Option<EstructuraPdf> {
    let catalogo = doc.trailer.get(b"Root").ok()?;
    let catalogo = dict_de(doc, catalogo)?;
    let raiz = catalogo.get(b"StructTreeRoot").ok()?;
    let raiz = dict_de(doc, raiz)?;
    // /RoleMap: roles personalizados (p. ej. Chapter -> Sect). Puede ser
    // un diccionario o una referencia a uno.
    let mut mapa_roles: HashMap<String, String> = HashMap::new();
    if let Ok(rm) = raiz.get(b"RoleMap") {
        if let Some(dict) = dict_de(doc, rm) {
            for (clave, valor) in dict.iter() {
                let clave = String::from_utf8_lossy(clave).into_owned();
                if let Some(res) = resolver(doc, valor) {
                    if let Ok(n) = res.as_name() {
                        mapa_roles
                            .insert(clave, String::from_utf8_lossy(n).into_owned());
                    }
                }
            }
        }
    }
    let mut caminante = Caminante {
        doc,
        paginas_por_id,
        mapa_roles,
        por_mcid: HashMap::new(),
        por_objeto: HashMap::new(),
        visitados: HashSet::new(),
        orden: 0,
        langs: HashMap::new(),
    };
    let ctx = Contexto::default();
    caminante.caminar_dict(raiz, &ctx, 0);
    // Idioma: el más frecuente entre los elementos; si ninguno trae
    // /Lang, el del catálogo.
    let mut idioma = caminante
        .langs
        .iter()
        .max_by_key(|(_, n)| *n)
        .map(|(l, _)| l.clone());
    if idioma.is_none() {
        idioma = cadena_de(doc, catalogo, b"Lang");
    }
    let elementos = caminante.por_mcid.len() + caminante.por_objeto.len();
    Some(EstructuraPdf {
        por_mcid: caminante.por_mcid,
        por_objeto: caminante.por_objeto,
        idioma,
        elementos,
    })
}

/// Normaliza un idioma de PDF a su etiqueta de Word: "es" -> "es-MX",
/// "en" -> "en-US"; las etiquetas con región (es-ES, en-US) se dejan
/// como están, y cualquier otro código pasa tal cual.
pub fn idioma_word(lang: &str) -> String {
    let base = lang.split(['-', '_']).next().unwrap_or(lang);
    match (lang, base) {
        (_, "es") if !lang.contains(['-', '_']) => "es-MX".to_string(),
        (_, "en") if !lang.contains(['-', '_']) => "en-US".to_string(),
        _ => lang.replace('_', "-"),
    }
}
