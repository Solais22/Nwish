//! Fuentes: registro de familias TTF y medida del texto con sus
//! métricas reales.
//!
//! La v0.5 (Word a PDF) cambia el modelo de "una sola familia" a un
//! registro: se escanean los directorios de fuentes del sistema, se
//! agrupan los TTF por familia (nombre de la tabla `name`, id 16 o
//! 1) y variante (negrita/cursiva por OS/2), y cada nombre que pide
//! el documento se resuelve a una familia instalada — con alias
//! para las familias de Word (Arial, Times New Roman, Calibri,
//! Cambria, Courier New) y una cadena de respaldo cuando la fuente
//! no está instalada (se usa la familia por defecto).

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::path::{Path, PathBuf};
use ttf_parser::{Face, GlyphId};

/// Un glifo ya moldeado por HarfBuzz (rustybuzz): con kerning y
/// ligaduras aplicados, como los dibuja Word.
#[derive(Debug, Clone)]
pub struct Glifo {
    /// Id del glifo en la fuente original.
    pub gid: u16,
    /// Avance moldeado en puntos (con kerning; lo que ocupa).
    pub avance_pt: f32,
    /// Avance crudo de la fuente en puntos (hmtx, sin kerning).
    pub avance_fuente_pt: f32,
    /// Desplazamiento horizontal del glifo en puntos.
    pub despl_x_pt: f32,
    /// Desplazamiento vertical del glifo en puntos.
    pub despl_y_pt: f32,
}

/// Las cuatro variantes de una misma familia.
pub struct Familia {
    /// Nombre canónico, como lo trae la tabla `name` del TTF.
    pub nombre: String,
    regular: Vec<u8>,
    negrita: Vec<u8>,
    cursiva: Vec<u8>,
    negrita_cursiva: Vec<u8>,
    /// ¿Existe la variante de verdad en el sistema? Cuando falta,
    /// se usan los bytes de la regular (el texto sale sin esa
    /// variante, pero no se rompe la conversión).
    pub variantes_reales: [bool; 4],
    /// Caras de rustybuzz (una por variante), sobre copias
    /// filtradas de los bytes: rustybuzz pide un préstamo
    /// estático, así que las copias se quedan reservadas mientras
    /// vive el programa (un proceso corto, de una conversión).
    caras: [rustybuzz::Face<'static>; 4],
}

impl Familia {
    fn bytes(&self, negrita: bool, cursiva: bool) -> &[u8] {
        match (negrita, cursiva) {
            (false, false) => &self.regular,
            (true, false) => &self.negrita,
            (false, true) => &self.cursiva,
            (true, true) => &self.negrita_cursiva,
        }
    }

    fn cara_rb(&self, negrita: bool, cursiva: bool) -> &rustybuzz::Face<'static> {
        match (negrita, cursiva) {
            (false, false) => &self.caras[0],
            (true, false) => &self.caras[1],
            (false, true) => &self.caras[2],
            (true, true) => &self.caras[3],
        }
    }
}

/// Registro de familias instaladas, con la familia por defecto.
pub struct Fuentes {
    familias: Vec<Familia>,
    /// Nombre normalizado (minúsculas, sin espacios de más) o alias
    /// -> índice de familia. Las claves son los nombres tal como
    /// los escribe Word ("arial", "times new roman", "calibri"...).
    por_nombre: HashMap<String, usize>,
    defecto: usize,
}

/// Alias de familias de Word a familias instaladas. El segundo
/// elemento es el respaldo cuando la primera no está instalada.
const ALIAS: &[(&str, &str, &str)] = &[
    ("arial", "Liberation Sans", "Liberation Sans"),
    ("helvetica", "Liberation Sans", "Liberation Sans"),
    ("times new roman", "Liberation Serif", "Liberation Serif"),
    ("times", "Liberation Serif", "Liberation Serif"),
    ("courier new", "Liberation Mono", "Liberation Mono"),
    ("courier", "Liberation Mono", "Liberation Mono"),
    ("calibri", "Carlito", "Liberation Sans"),
    ("cambria", "Caladea", "Liberation Serif"),
    ("carlito", "Carlito", "Liberation Sans"),
    ("caladea", "Caladea", "Liberation Serif"),
    ("montserrat", "Montserrat", "Liberation Sans"),
];

impl Fuentes {
    /// Carga el registro: escanea el directorio dado (recursivo)
    /// y los directorios habituales del sistema
    /// (`/usr/share/fonts/truetype/liberation`,
    /// `/usr/share/fonts/truetype/dejavu`, `~/.fonts`).
    pub fn cargar(dir: &Path) -> Result<Self, Box<dyn Error>> {
        let mut dirs: Vec<PathBuf> = vec![dir.to_path_buf()];
        for d in [
            "/usr/share/fonts/truetype/liberation",
            "/usr/share/fonts/truetype/dejavu",
        ] {
            let p = PathBuf::from(d);
            if p != *dir {
                dirs.push(p);
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join(".fonts"));
        }

        let mut archivos: Vec<PathBuf> = Vec::new();
        let mut vistos: HashSet<PathBuf> = HashSet::new();
        for d in &dirs {
            escanear_dir(d, 0, &mut archivos, &mut vistos);
        }

        // Agrupa los TTF por familia y variante.
        let mut grupos: HashMap<String, [Option<Vec<u8>>; 4]> = HashMap::new();
        for ruta in &archivos {
            let Ok(bytes) = std::fs::read(ruta) else {
                continue;
            };
            let Ok(cara) = Face::parse(&bytes, 0) else {
                continue;
            };
            let Some(nombre) = nombre_familia(&cara) else {
                continue;
            };
            let variante = match (cara.is_bold(), cara.is_italic()) {
                (false, false) => 0,
                (true, false) => 1,
                (false, true) => 2,
                (true, true) => 3,
            };
            let entrada = grupos.entry(nombre).or_default();
            if entrada[variante].is_none() {
                entrada[variante] = Some(bytes);
            }
        }

        let mut familias: Vec<Familia> = Vec::new();
        for (nombre, variantes) in grupos {
            let Some(regular) = variantes[0].clone().or_else(|| {
                variantes
                    .iter()
                    .find_map(|v| v.clone())
            }) else {
                continue;
            };
            let tomar = |i: usize| {
                variantes[i]
                    .clone()
                    .unwrap_or_else(|| regular.clone())
            };
            let negrita = tomar(1);
            let cursiva = tomar(2);
            let negrita_cursiva = tomar(3);
            let reales = [
                variantes[0].is_some(),
                variantes[1].is_some(),
                variantes[2].is_some(),
                variantes[3].is_some(),
            ];
            let caras = [
                cara_rb(&regular),
                cara_rb(&negrita),
                cara_rb(&cursiva),
                cara_rb(&negrita_cursiva),
            ];
            familias.push(Familia {
                nombre,
                regular,
                negrita,
                cursiva,
                negrita_cursiva,
                variantes_reales: reales,
                caras,
            });
        }
        if familias.is_empty() {
            return Err(format!(
                "no encontré ninguna fuente TTF en {} ni en los directorios del sistema",
                dir.display()
            )
            .into());
        }
        familias.sort_by(|a, b| a.nombre.cmp(&b.nombre));

        let mut por_nombre: HashMap<String, usize> = HashMap::new();
        for (i, f) in familias.iter().enumerate() {
            por_nombre.insert(normalizar(&f.nombre), i);
        }
        for (alias, primera, respaldo) in ALIAS {
            let destino = por_nombre
                .get(&normalizar(primera))
                .copied()
                .or_else(|| por_nombre.get(&normalizar(respaldo)).copied());
            if let Some(idx) = destino {
                por_nombre.entry(alias.to_string()).or_insert(idx);
            }
        }

        // Familia por defecto: Liberation Sans, si no DejaVu Sans,
        // si no la primera por orden alfabético.
        let defecto = por_nombre
            .get("liberation sans")
            .copied()
            .or_else(|| por_nombre.get("dejavu sans").copied())
            .unwrap_or(0);

        Ok(Fuentes {
            familias,
            por_nombre,
            defecto,
        })
    }

    /// Nombre canónico de la familia que corresponde a un nombre
    /// de fuente pedido por el documento (con alias y respaldo).
    /// Vacío o desconocido -> la familia por defecto.
    pub fn clave(&self, nombre: &str) -> String {
        let n = normalizar(nombre);
        if n.is_empty() {
            return self.familias[self.defecto].nombre.clone();
        }
        match self.por_nombre.get(&n) {
            Some(&i) => self.familias[i].nombre.clone(),
            None => self.familias[self.defecto].nombre.clone(),
        }
    }

    /// ¿Se conoce este nombre de fuente (familia instalada o alias)?
    pub fn es_conocida(&self, nombre: &str) -> bool {
        let n = normalizar(nombre);
        !n.is_empty() && self.por_nombre.contains_key(&n)
    }

    /// Nombre de la familia por defecto.
    pub fn nombre_defecto(&self) -> &str {
        &self.familias[self.defecto].nombre
    }

    /// Familias instaladas, por nombre canónico.
    pub fn lista_familias(&self) -> Vec<&str> {
        self.familias.iter().map(|f| f.nombre.as_str()).collect()
    }

    /// La familia de una clave canónica (o de cualquier nombre:
    /// se resuelve con alias y respaldo).
    pub fn familia(&self, nombre: &str) -> &Familia {
        let clave = self.clave(nombre);
        self.familias
            .iter()
            .find(|f| f.nombre == clave)
            .unwrap_or(&self.familias[self.defecto])
    }

    /// Los bytes de una variante, para incrustarla en el PDF.
    pub fn bytes(&self, familia: &str, negrita: bool, cursiva: bool) -> &[u8] {
        self.familia(familia).bytes(negrita, cursiva)
    }

    /// La cara (métricas) de una variante.
    pub fn cara(&self, familia: &str, negrita: bool, cursiva: bool) -> Face<'_> {
        Face::parse(self.bytes(familia, negrita, cursiva), 0).expect("fuente inválida")
    }

    /// La cara de rustybuzz de una variante (para moldear texto).
    fn cara_rb(&self, familia: &str, negrita: bool, cursiva: bool) -> &rustybuzz::Face<'static> {
        self.familia(familia).cara_rb(negrita, cursiva)
    }

    /// Moldea un texto con HarfBuzz: kerning y ligaduras aplicados.
    /// Devuelve los glifos en orden, con sus avances y desplazamientos.
    pub fn moldear(
        &self,
        familia: &str,
        texto: &str,
        negrita: bool,
        cursiva: bool,
        tamano_pt: f32,
    ) -> Vec<Glifo> {
        if texto.is_empty() {
            return Vec::new();
        }
        let cara_rb = self.cara_rb(familia, negrita, cursiva);
        let mut bufer = rustybuzz::UnicodeBuffer::new();
        bufer.push_str(texto);
        let moldeado = rustybuzz::shape(cara_rb, &[], bufer);
        let infos = moldeado.glyph_infos();
        let pos = moldeado.glyph_positions();
        let cara = self.cara(familia, negrita, cursiva);
        let escala = tamano_pt / cara.units_per_em() as f32;
        infos
            .iter()
            .zip(pos.iter())
            .map(|(info, p)| {
                let gid = info.glyph_id as u16;
                let avance_fuente =
                    cara.glyph_hor_advance(GlyphId(gid)).unwrap_or(0) as f32 * escala;
                Glifo {
                    gid,
                    avance_pt: p.x_advance as f32 * escala,
                    avance_fuente_pt: avance_fuente,
                    despl_x_pt: p.x_offset as f32 * escala,
                    despl_y_pt: p.y_offset as f32 * escala,
                }
            })
            .collect()
    }

    /// Ancho de un texto en puntos, con su familia, variante y tamaño.
    /// Ahora moldeado (con kerning y ligaduras), igual que al dibujar.
    pub fn ancho_texto_pt(
        &self,
        familia: &str,
        texto: &str,
        negrita: bool,
        cursiva: bool,
        tamano_pt: f32,
    ) -> f32 {
        self.moldear(familia, texto, negrita, cursiva, tamano_pt)
            .iter()
            .map(|g| g.avance_pt)
            .sum()
    }

    /// Altura de una línea (ascendente + descendente + hueco), en puntos.
    pub fn altura_linea_pt(&self, familia: &str, tamano_pt: f32) -> f32 {
        let cara = self.cara(familia, false, false);
        let escala = tamano_pt / cara.units_per_em() as f32;
        (cara.ascender() - cara.descender() + cara.line_gap()) as f32 * escala
    }

    /// Ascendente de una variante y tamaño, en puntos.
    pub fn ascenso_pt(&self, familia: &str, negrita: bool, cursiva: bool, tamano_pt: f32) -> f32 {
        let cara = self.cara(familia, negrita, cursiva);
        let escala = tamano_pt / cara.units_per_em() as f32;
        cara.ascender() as f32 * escala
    }

    /// Métricas del subrayado de una variante y tamaño: (posición
    /// bajo la línea base en puntos — negativa —, grosor en puntos).
    /// Salen de la tabla `post` de la fuente; si no trae, se usa
    /// una posición y un grosor típicos.
    pub fn subrayado_pt(
        &self,
        familia: &str,
        negrita: bool,
        cursiva: bool,
        tamano_pt: f32,
    ) -> (f32, f32) {
        let cara = self.cara(familia, negrita, cursiva);
        let escala = tamano_pt / cara.units_per_em() as f32;
        match cara.underline_metrics() {
            Some(m) => (
                m.position as f32 * escala,
                (m.thickness as f32 * escala).max(0.5),
            ),
            None => (-0.1 * tamano_pt, (0.05 * tamano_pt).max(0.5)),
        }
    }
}

/// Escanea un directorio (recursivo, hasta 3 niveles) buscando
/// archivos .ttf. Las rutas ya vistas no se repiten.
fn escanear_dir(dir: &Path, profundidad: u32, archivos: &mut Vec<PathBuf>, vistos: &mut HashSet<PathBuf>) {
    if profundidad > 3 {
        return;
    }
    let Ok(entradas) = std::fs::read_dir(dir) else {
        return;
    };
    for entrada in entradas.flatten() {
        let ruta = entrada.path();
        if ruta.is_dir() {
            escanear_dir(&ruta, profundidad + 1, archivos, vistos);
        } else if ruta
            .extension()
            .map(|e| e.eq_ignore_ascii_case("ttf"))
            .unwrap_or(false)
        {
            if let Ok(canonica) = ruta.canonicalize() {
                if vistos.insert(canonica) {
                    archivos.push(ruta);
                }
            } else if vistos.insert(ruta.clone()) {
                archivos.push(ruta);
            }
        }
    }
}

/// Nombre de familia de un TTF: la tipográfica (id 16) si la trae,
/// si no la de familia (id 1).
fn nombre_familia(cara: &Face) -> Option<String> {
    let mut familia: Option<String> = None;
    let mut tipografica: Option<String> = None;
    for n in cara.names() {
        if n.name_id == 16 {
            tipografica = n.to_string();
        } else if n.name_id == 1 {
            familia = n.to_string();
        }
    }
    tipografica
        .or(familia)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Normaliza un nombre de fuente para buscarlo: minúsculas y
/// espacios simples.
fn normalizar(nombre: &str) -> String {
    nombre
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Puntos a milímetros.
pub fn pt_a_mm(pt: f32) -> f32 {
    pt * 25.4 / 72.0
}

/// Milímetros a puntos.
pub fn mm_a_pt(mm: f32) -> f32 {
    mm * 72.0 / 25.4
}

/// Cara de rustybuzz sobre una copia filtrada de los bytes de una
/// fuente (rustybuzz pide un préstamo estático).
fn cara_rb(bytes: &[u8]) -> rustybuzz::Face<'static> {
    let estatico: &'static [u8] = Box::leak(bytes.to_vec().into_boxed_slice());
    rustybuzz::Face::from_slice(estatico, 0).expect("fuente inválida")
}
