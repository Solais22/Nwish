//! Numeración de Word (numbering.xml): listas numeradas y con
//! viñetas, con sus niveles, formatos y sangrías.

use quick_xml::events::Event;
use quick_xml::name::QName;
use quick_xml::Reader;
use std::collections::HashMap;
use std::error::Error;
use std::io::Cursor;

/// Formato de un nivel de lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatoNivel {
    Decimal,
    Bullet,
    LetraMinuscula,
    LetraMayuscula,
    RomanoMinuscula,
    RomanoMayuscula,
}

/// Un nivel de una lista: formato, texto y sangrías.
#[derive(Debug, Clone)]
pub struct Nivel {
    pub formato: FormatoNivel,
    /// Texto de la etiqueta, p. ej. "%1." o "".
    pub texto: String,
    /// Número con el que empieza el nivel.
    pub inicio: u32,
    /// Sangría izquierda en puntos (w:ind w:left).
    pub izquierda_pt: f32,
    /// Sangría colgante en puntos (w:ind w:hanging).
    pub colgante_pt: f32,
}

impl Default for Nivel {
    fn default() -> Self {
        Nivel {
            formato: FormatoNivel::Decimal,
            texto: "%1.".to_string(),
            inicio: 1,
            izquierda_pt: 36.0,
            colgante_pt: 18.0,
        }
    }
}

/// Toda la numeración del documento.
#[derive(Debug, Default)]
pub struct Numeracion {
    /// abstractNumId -> ilvl -> nivel.
    pub abstractos: HashMap<u32, HashMap<u32, Nivel>>,
    /// numId -> abstractNumId.
    pub nums: HashMap<u32, u32>,
    /// (numId, ilvl) -> número inicial (startOverride).
    pub inicios: HashMap<(u32, u32), u32>,
    /// (numId, ilvl) -> nivel que pisa al del abstracto (lvlOverride).
    pub niveles_sustitutos: HashMap<(u32, u32), Nivel>,
    pub avisos: Vec<String>,
}

impl Numeracion {
    /// Lee numbering.xml. Si viene vacío, devuelve numeración vacía.
    pub fn leer(xml: &[u8]) -> Result<Numeracion, Box<dyn Error>> {
        let mut num = Numeracion::default();
        let mut lector = Reader::from_reader(Cursor::new(xml));
        lector.config_mut().trim_text(false);

        let mut abstracto_actual: Option<u32> = None;
        let mut nivel_actual: Option<Nivel> = None;
        let mut nivel_ilvl: Option<u32> = None;
        let mut num_actual: Option<u32> = None;
        let mut sustituto_actual: Option<(u32, u32)> = None;
        let mut en_p_pr = false;
        let mut buf = Vec::new();

        loop {
            let evento = lector.read_event_into(&mut buf)?;
            match evento {
                Event::Start(ref e) => match e.name() {
                    QName(b"w:abstractNum") => {
                        if let Some(v) = crate::estilos::atributo(e, b"w:abstractNumId") {
                            abstracto_actual = v.parse::<u32>().ok();
                        }
                    }
                    QName(b"w:lvl") => {
                        if let Some(v) = crate::estilos::atributo(e, b"w:ilvl") {
                            nivel_ilvl = v.parse::<u32>().ok();
                        }
                        nivel_actual = Some(Nivel::default());
                    }
                    QName(b"w:pPr") => en_p_pr = true,
                    QName(b"w:num") => {
                        if let Some(v) = crate::estilos::atributo(e, b"w:numId") {
                            num_actual = v.parse::<u32>().ok();
                        }
                    }
                    QName(b"w:lvlOverride") => {
                        if let Some(n) = num_actual {
                            if let Some(v) = crate::estilos::atributo(e, b"w:ilvl") {
                                if let Ok(ilvl) = v.parse::<u32>() {
                                    sustituto_actual = Some((n, ilvl));
                                }
                            }
                        }
                    }
                    _ => {
                        if let Some(n) = nivel_actual.as_mut() {
                            aplicar_elemento_nivel(e, n, en_p_pr, &mut num.avisos);
                        }
                    }
                },
                Event::Empty(ref e) => match e.name() {
                    QName(b"w:abstractNumId") => {
                        if let (Some(n), Some(v)) =
                            (num_actual, crate::estilos::atributo(e, b"w:val"))
                        {
                            if let Ok(a) = v.parse::<u32>() {
                                num.nums.insert(n, a);
                            }
                        }
                    }
                    QName(b"w:startOverride") => {
                        if let (Some(clave), Some(v)) =
                            (sustituto_actual, crate::estilos::atributo(e, b"w:val"))
                        {
                            if let Ok(s) = v.parse::<u32>() {
                                num.inicios.insert(clave, s);
                            }
                        }
                    }
                    _ => {
                        if let Some(n) = nivel_actual.as_mut() {
                            aplicar_elemento_nivel(e, n, en_p_pr, &mut num.avisos);
                        }
                    }
                },
                Event::End(ref e) => match e.name() {
                    QName(b"w:abstractNum") => abstracto_actual = None,
                    QName(b"w:lvl") => {
                        // Antes el nivel se tomaba dentro de la
                        // tupla del primer `if let` y, si el patrón
                        // fallaba (nivel sustituto: sin abstracto),
                        // el `take()` ya lo había consumido y el
                        // nivel se perdía: el lvlOverride con su
                        // propio w:lvl se ignoraba entero y solo
                        // sobrevivía el startOverride.
                        if let Some(n) = nivel_actual.take() {
                            if let (Some(a), Some(ilvl)) =
                                (abstracto_actual, nivel_ilvl)
                            {
                                num.abstractos.entry(a).or_default().insert(ilvl, n);
                            } else if let Some(clave) = sustituto_actual {
                                num.niveles_sustitutos.insert(clave, n);
                            }
                        }
                        nivel_ilvl = None;
                    }
                    QName(b"w:pPr") => en_p_pr = false,
                    QName(b"w:num") => num_actual = None,
                    QName(b"w:lvlOverride") => sustituto_actual = None,
                    _ => {}
                },
                Event::Eof => break,
                _ => {}
            }
            buf.clear();
        }

        Ok(num)
    }

    /// Nivel de una lista, con el sustituto por encima del abstracto.
    /// Si el nivel pedido no existe, usa el nivel 0 del mismo abstracto.
    pub fn nivel(&self, num_id: u32, ilvl: u32) -> Option<&Nivel> {
        if let Some(n) = self.niveles_sustitutos.get(&(num_id, ilvl)) {
            return Some(n);
        }
        let abstracto = self.nums.get(&num_id)?;
        let niveles = self.abstractos.get(abstracto)?;
        niveles.get(&ilvl).or_else(|| niveles.get(&0))
    }

    /// Número inicial de un nivel (startOverride gana al del nivel).
    pub fn inicio(&self, num_id: u32, ilvl: u32, nivel: &Nivel) -> u32 {
        self.inicios
            .get(&(num_id, ilvl))
            .copied()
            .unwrap_or(nivel.inicio)
    }

    /// Etiqueta de un ítem con viñeta: el texto del nivel, con los
    /// caracteres privados de la fuente Symbol convertidos a viñetas.
    pub fn texto_vineta(nivel: &Nivel) -> String {
        nivel
            .texto
            .chars()
            .map(|c| match c {
                '\u{F0B7}' => '•',
                '\u{F0A7}' => '▪',
                '\u{F0D8}' => '➢',
                _ => c,
            })
            .collect()
    }

    /// Etiqueta de un ítem numerado: sustituye %1..%9 por los
    /// contadores de cada nivel, con su propio formato.
    pub fn formatear_texto(
        &self,
        nivel: &Nivel,
        num_id: u32,
        ilvl: u32,
        contadores: &HashMap<(u32, u32), u32>,
    ) -> String {
        let mut texto = nivel.texto.clone();
        for k in 1..=9u32 {
            let clave = format!("%{}", k);
            if texto.contains(&clave) {
                let valor = contadores
                    .get(&(num_id, k - 1))
                    .copied()
                    .unwrap_or_else(|| {
                        self.nivel(num_id, k - 1)
                            .map(|n| self.inicio(num_id, k - 1, n))
                            .unwrap_or(1)
                    });
                let formato = self
                    .nivel(num_id, k - 1)
                    .map(|n| n.formato)
                    .unwrap_or(FormatoNivel::Decimal);
                let _ = ilvl;
                texto = texto.replace(&clave, &formatear_numero(valor, formato));
            }
        }
        texto
    }
}

/// Aplica un elemento hijo de un nivel (w:numFmt, w:lvlText,
/// w:start, w:ind). Vale para eventos Start y Empty.
fn aplicar_elemento_nivel(
    e: &quick_xml::events::BytesStart,
    n: &mut Nivel,
    en_p_pr: bool,
    avisos: &mut Vec<String>,
) {
    match e.name() {
        QName(b"w:numFmt") => {
            if let Some(v) = crate::estilos::atributo(e, b"w:val") {
                n.formato = match v.as_str() {
                    "bullet" => FormatoNivel::Bullet,
                    "lowerLetter" => FormatoNivel::LetraMinuscula,
                    "upperLetter" => FormatoNivel::LetraMayuscula,
                    "lowerRoman" => FormatoNivel::RomanoMinuscula,
                    "upperRoman" => FormatoNivel::RomanoMayuscula,
                    "decimal" => FormatoNivel::Decimal,
                    otro => {
                        avisos.push(format!(
                            "formato de lista '{}' no soportado, se usa decimal",
                            otro
                        ));
                        FormatoNivel::Decimal
                    }
                };
            }
        }
        QName(b"w:lvlText") => {
            if let Some(v) = crate::estilos::atributo(e, b"w:val") {
                n.texto = v;
            }
        }
        QName(b"w:start") => {
            if let Some(v) = crate::estilos::atributo(e, b"w:val") {
                n.inicio = v.parse::<u32>().unwrap_or(1);
            }
        }
        QName(b"w:ind") if en_p_pr => {
            if let Some(v) = crate::estilos::atributo(e, b"w:left") {
                if let Ok(t) = v.parse::<f32>() {
                    n.izquierda_pt = t / 20.0;
                }
            }
            if let Some(v) = crate::estilos::atributo(e, b"w:hanging") {
                if let Ok(t) = v.parse::<f32>() {
                    n.colgante_pt = t / 20.0;
                }
            }
        }
        _ => {}
    }
}

/// Un número con su formato de lista.
pub fn formatear_numero(n: u32, formato: FormatoNivel) -> String {
    match formato {
        FormatoNivel::Decimal | FormatoNivel::Bullet => n.to_string(),
        FormatoNivel::LetraMinuscula => letras(n, false),
        FormatoNivel::LetraMayuscula => letras(n, true),
        FormatoNivel::RomanoMinuscula => romano(n, false),
        FormatoNivel::RomanoMayuscula => romano(n, true),
    }
}

/// 1 -> a, 26 -> z, 27 -> aa.
fn letras(mut n: u32, mayus: bool) -> String {
    if n == 0 {
        return String::new();
    }
    let mut s = String::new();
    while n > 0 {
        n -= 1;
        let c = (b'a' + (n % 26) as u8) as char;
        s.insert(0, c);
        n /= 26;
    }
    if mayus {
        s.to_uppercase()
    } else {
        s
    }
}

/// 4 -> iv, 9 -> ix, 14 -> xiv.
fn romano(mut n: u32, mayus: bool) -> String {
    if n == 0 {
        return String::new();
    }
    const TABLA: &[(u32, &str)] = &[
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut s = String::new();
    for (valor, letra) in TABLA {
        while n >= *valor {
            s.push_str(letra);
            n -= valor;
        }
    }
    if mayus {
        s.to_uppercase()
    } else {
        s
    }
}
