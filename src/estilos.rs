//! Estilos de Word (styles.xml): estilos de párrafo y de carácter,
//! con herencia por `basedOn` y valores por defecto del documento.
//! El formato directo del documento siempre gana sobre el estilo.

use crate::modelo::{Alineacion, Borde, BordesTabla};
use quick_xml::events::BytesStart;
use quick_xml::events::Event;
use quick_xml::name::QName;
use quick_xml::Reader;
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::io::Cursor;

/// Formato de párrafo, todo opcional: solo lo que el estilo define.
#[derive(Debug, Clone, Default)]
pub struct FormatoParrafo {
    pub alineacion: Option<Alineacion>,
    pub espacio_antes_pt: Option<f32>,
    pub espacio_despues_pt: Option<f32>,
    /// Interlineado como múltiplo (1.0 = sencillo).
    pub interlineado: Option<f32>,
    /// Sangría izquierda en puntos (w:ind w:left, en twips/20).
    pub sangria_izq_pt: Option<f32>,
    /// Sangría colgante en puntos (w:ind w:hanging, en twips/20).
    pub sangria_colgante_pt: Option<f32>,
    /// Sangría de primera línea en puntos (w:ind w:firstLine).
    /// Negativa es una sangría colgante escrita a la antigua.
    pub sangria_primera_linea_pt: Option<f32>,
    /// Numeración del estilo (w:numPr): id de numeración.
    pub num_id: Option<u32>,
    /// Nivel de la lista (w:ilvl). 0 si no se dice.
    pub ilvl: Option<u32>,
    /// Espaciado contextual (w:contextualSpacing): sin espacio
    /// entre párrafos seguidos del mismo estilo.
    pub contextual_spacing: Option<bool>,
}

/// Formato de corrida, todo opcional.
#[derive(Debug, Clone, Default)]
pub struct FormatoCorrida {
    pub negrita: Option<bool>,
    pub cursiva: Option<bool>,
    /// Familia de fuente (w:rFonts w:ascii o w:hAnsi).
    pub fuente: Option<String>,
    /// Subrayado (w:u; "none" es falso).
    pub subrayado: Option<bool>,
    /// Tamaño en puntos.
    pub tamano_pt: Option<f32>,
    /// Color en hexadecimal RRGGBB.
    pub color: Option<String>,
    /// Superíndice (w:vertAlign w:val="superscript").
    pub superindice: Option<bool>,

}

impl FormatoParrafo {
    /// Combina dos formatos: los valores de `encima` ganan sobre los
    /// de `self` cuando están definidos.
    pub fn combinar(&self, encima: &FormatoParrafo) -> FormatoParrafo {
        FormatoParrafo {
            alineacion: encima.alineacion.or(self.alineacion),
            espacio_antes_pt: encima.espacio_antes_pt.or(self.espacio_antes_pt),
            espacio_despues_pt: encima.espacio_despues_pt.or(self.espacio_despues_pt),
            interlineado: encima.interlineado.or(self.interlineado),
            sangria_izq_pt: encima.sangria_izq_pt.or(self.sangria_izq_pt),
            sangria_colgante_pt: encima.sangria_colgante_pt.or(self.sangria_colgante_pt),
            sangria_primera_linea_pt: encima
                .sangria_primera_linea_pt
                .or(self.sangria_primera_linea_pt),
            num_id: encima.num_id.or(self.num_id),
            ilvl: encima.ilvl.or(self.ilvl),
            contextual_spacing: encima.contextual_spacing.or(self.contextual_spacing),
        }
    }
}

impl FormatoCorrida {
    /// Combina dos formatos: los valores de `encima` ganan.
    pub fn combinar(&self, encima: &FormatoCorrida) -> FormatoCorrida {
        FormatoCorrida {
            negrita: encima.negrita.or(self.negrita),
            cursiva: encima.cursiva.or(self.cursiva),
            fuente: encima.fuente.clone().or_else(|| self.fuente.clone()),
            subrayado: encima.subrayado.or(self.subrayado),
            tamano_pt: encima.tamano_pt.or(self.tamano_pt),
            color: encima.color.clone().or_else(|| self.color.clone()),
            superindice: encima.superindice.or(self.superindice),
        }
    }
}

/// Un estilo de Word.
#[derive(Debug, Clone)]
pub struct Estilo {
    pub id: String,
    pub es_caracter: bool,
    pub based_on: Option<String>,
    pub parrafo: FormatoParrafo,
    pub corrida: FormatoCorrida,
    /// Bordes de tabla del estilo (solo estilos de tabla).
    pub bordes_tabla: BordesTabla,
    /// Márgenes internos de celda del estilo, en mm:
    /// superior, derecho, inferior, izquierdo. None = no definido.
    pub margen_celda_mm: [Option<f32>; 4],
}

/// Todos los estilos del documento, ya resueltos.
#[derive(Debug, Default)]
pub struct Estilos {
    pub estilos: HashMap<String, Estilo>,
    pub doc_defaults_parrafo: FormatoParrafo,
    pub doc_defaults_corrida: FormatoCorrida,
    /// Avisos: estilos referenciados que no existen, etc.
    pub avisos: Vec<String>,
}

impl Estilos {
    /// Lee styles.xml. Si viene vacío, devuelve estilos vacíos.
    pub fn leer(xml: &[u8]) -> Result<Estilos, Box<dyn Error>> {
        let mut estilos = Estilos::default();
        let mut lector = Reader::from_reader(Cursor::new(xml));
        lector.config_mut().trim_text(false);

        let mut en_rpr_default = false;
        let mut en_ppr_default = false;
        let mut actual: Option<Estilo> = None;
        let mut en_p_pr = false;
        let mut en_r_pr = false;
        let mut en_num_pr = false;
        let mut en_tbl_pr = false;
        let mut en_tbl_bordes = false;
        let mut en_tbl_cell_mar = false;
        let mut num_id: Option<u32> = None;
        let mut num_ilvl: Option<u32> = None;
        let mut buf = Vec::new();

        // A dónde van los elementos de formato según el contexto.
        // El orden importa: los valores por defecto van primero.
        macro_rules! ruta_rpr {
            ($e:expr) => {
                if en_rpr_default {
                    leer_rpr_elemento($e.name().as_ref(), $e, &mut estilos.doc_defaults_corrida);
                } else if let Some(a) = actual.as_mut() {
                    leer_rpr_elemento($e.name().as_ref(), $e, &mut a.corrida);
                }
            };
        }
        macro_rules! ruta_ppr {
            ($e:expr) => {
                if en_ppr_default {
                    leer_ppr_elemento($e.name().as_ref(), $e, &mut estilos.doc_defaults_parrafo);
                } else if let Some(a) = actual.as_mut() {
                    leer_ppr_elemento($e.name().as_ref(), $e, &mut a.parrafo);
                }
            };
        }

        loop {
            let evento = lector.read_event_into(&mut buf)?;
            match evento {
                Event::Start(ref e) => match e.name() {
                    QName(b"w:rPrDefault") => en_rpr_default = true,
                    QName(b"w:pPrDefault") => en_ppr_default = true,
                    QName(b"w:style") => {
                        let id = atributo(e, b"w:styleId").unwrap_or_default();
                        let tipo = atributo(e, b"w:type").unwrap_or_default();
                        actual = Some(Estilo {
                            id,
                            es_caracter: tipo == "character",
                            based_on: None,
                            parrafo: FormatoParrafo::default(),
                            corrida: FormatoCorrida::default(),
                            bordes_tabla: BordesTabla::default(),
                            margen_celda_mm: [None, None, None, None],
                        });
                    }
                    QName(b"w:pPr") => en_p_pr = true,
                    QName(b"w:rPr") => en_r_pr = true,
                    QName(b"w:tblPr") => en_tbl_pr = true,
                    QName(b"w:tblBorders") if en_tbl_pr => en_tbl_bordes = true,
                    QName(b"w:tblCellMar") if en_tbl_pr => en_tbl_cell_mar = true,
                    QName(b"w:numPr") if en_p_pr => {
                        en_num_pr = true;
                        num_id = None;
                        num_ilvl = None;
                    }
                    _ => {
                        if en_r_pr {
                            ruta_rpr!(e);
                        } else if en_p_pr {
                            ruta_ppr!(e);
                        }
                    }
                },
                Event::Empty(ref e) => match e.name() {
                    QName(b"w:basedOn") => {
                        if let Some(a) = actual.as_mut() {
                            a.based_on = atributo(e, b"w:val");
                        }
                    }
                    QName(b"w:numId") if en_num_pr => {
                        if let Some(v) = atributo(e, b"w:val") {
                            num_id = v.parse::<u32>().ok();
                        }
                    }
                    QName(b"w:ilvl") if en_num_pr => {
                        if let Some(v) = atributo(e, b"w:val") {
                            num_ilvl = v.parse::<u32>().ok();
                        }
                    }
                    _ => {
                        if en_tbl_bordes {
                            if let Some(a) = actual.as_mut() {
                                let borde = leer_borde(e);
                                match e.name().as_ref() {
                                    b"w:top" => a.bordes_tabla.superior = Some(borde),
                                    b"w:bottom" => a.bordes_tabla.inferior = Some(borde),
                                    b"w:left" => a.bordes_tabla.izquierdo = Some(borde),
                                    b"w:right" => a.bordes_tabla.derecho = Some(borde),
                                    b"w:insideH" => a.bordes_tabla.dentro_h = Some(borde),
                                    b"w:insideV" => a.bordes_tabla.dentro_v = Some(borde),
                                    _ => {}
                                }
                            }
                        } else if en_tbl_cell_mar {
                            if let Some(a) = actual.as_mut() {
                                if let Some(v) = atributo(e, b"w:w") {
                                    if let Ok(t) = v.parse::<f32>() {
                                        let mm = t / 20.0 * 25.4 / 72.0;
                                        let idx = match e.name().as_ref() {
                                            b"w:top" => Some(0),
                                            b"w:right" => Some(1),
                                            b"w:bottom" => Some(2),
                                            b"w:left" => Some(3),
                                            _ => None,
                                        };
                                        if let Some(i) = idx {
                                            a.margen_celda_mm[i] = Some(mm);
                                        }
                                    }
                                }
                            }
                        } else if en_r_pr {
                            ruta_rpr!(e);
                        } else if en_p_pr {
                            ruta_ppr!(e);
                        }
                    }
                },
                Event::End(ref e) => match e.name() {
                    QName(b"w:rPrDefault") => en_rpr_default = false,
                    QName(b"w:pPrDefault") => en_ppr_default = false,
                    QName(b"w:pPr") => en_p_pr = false,
                    QName(b"w:rPr") => en_r_pr = false,
                    QName(b"w:tblPr") => en_tbl_pr = false,
                    QName(b"w:tblBorders") => en_tbl_bordes = false,
                    QName(b"w:tblCellMar") => en_tbl_cell_mar = false,
                    QName(b"w:numPr") => {
                        en_num_pr = false;
                        if let Some(a) = actual.as_mut() {
                            a.parrafo.num_id = num_id;
                            a.parrafo.ilvl = num_ilvl;
                        }
                    }
                    QName(b"w:style") => {
                        if let Some(a) = actual.take() {
                            estilos.estilos.insert(a.id.clone(), a);
                        }
                    }
                    _ => {}
                },
                Event::Eof => break,
                _ => {}
            }
            buf.clear();
        }

        Ok(estilos)
    }

    /// Formato de párrafo de un estilo, siguiendo la cadena basedOn
    /// (el estilo propio gana sobre el base).
    pub fn formato_parrafo(&self, id: &str) -> FormatoParrafo {
        self.cadena(id)
            .iter()
            .rev()
            .fold(FormatoParrafo::default(), |acc, e| acc.combinar(&e.parrafo))
    }

    /// Formato de corrida de un estilo, siguiendo la cadena basedOn.
    /// `caracter` indica si se busca un estilo de carácter.
    pub fn formato_corrida(&self, id: &str, caracter: bool) -> FormatoCorrida {
        self.cadena(id)
            .iter()
            .rev()
            .fold(FormatoCorrida::default(), |acc, e| {
                if e.es_caracter == caracter {
                    acc.combinar(&e.corrida)
                } else {
                    acc
                }
            })
    }

    /// Cadena de un estilo: él mismo y sus bases, del más concreto
    /// al más general. Corta si hay un ciclo o falta un eslabón.
    fn cadena(&self, id: &str) -> Vec<&Estilo> {
        let mut cadena = Vec::new();
        let mut vistos = HashSet::new();
        let mut actual = Some(id.to_string());
        while let Some(cid) = actual {
            if !vistos.insert(cid.clone()) {
                break;
            }
            match self.estilos.get(&cid) {
                Some(e) => {
                    cadena.push(e);
                    actual = e.based_on.clone();
                }
                None => break,
            }
        }
        cadena
    }

    /// Bordes y márgenes de celda de un estilo de tabla, siguiendo
    /// la cadena basedOn (el estilo propio gana sobre el base).
    pub fn formato_tabla(&self, id: &str) -> (BordesTabla, [Option<f32>; 4]) {
        let mut bordes = BordesTabla::default();
        let mut margenes: [Option<f32>; 4] = [None, None, None, None];
        for e in self.cadena(id).iter().rev() {
            bordes = bordes.combinar(&e.bordes_tabla);
            for i in 0..4 {
                if margenes[i].is_none() {
                    margenes[i] = e.margen_celda_mm[i];
                }
            }
        }
        (bordes, margenes)
    }

    /// ¿Existe un estilo con este id?
    pub fn existe(&self, id: &str) -> bool {
        self.estilos.contains_key(id)
    }
}

/// Lee un borde de tabla (w:top, w:left, ...) y lo convierte en
/// Borde. w:sz viene en octavos de punto; "none"/"nil" es grosor 0
/// (sin borde). Color "auto" o inválido es negro (None).
pub(crate) fn leer_borde(e: &BytesStart) -> Borde {
    let val = atributo(e, b"w:val").unwrap_or_default();
    if val == "none" || val == "nil" {
        return Borde {
            ancho_pt: 0.0,
            color: None,
        };
    }
    let ancho_pt = atributo(e, b"w:sz")
        .and_then(|v| v.parse::<f32>().ok())
        .map(|sz| sz / 8.0)
        .unwrap_or(0.5);
    let color = match atributo(e, b"w:color").as_deref() {
        Some(c) if c.len() == 6 && c.chars().all(|ch| ch.is_ascii_hexdigit()) => {
            Some(c.to_string())
        }
        _ => None,
    };
    Borde { ancho_pt, color }
}

/// Lee un elemento de propiedades de corrida (w:b, w:i, w:sz,
/// w:color, w:rFonts, w:u...) y lo aplica al formato. Vale para
/// eventos Start y Empty, y para document.xml y styles.xml.
pub(crate) fn leer_rpr_elemento(
    nombre: &[u8],
    e: &BytesStart,
    f: &mut FormatoCorrida,
) {
    match nombre {
        b"w:b" => f.negrita = Some(valor_booleano(e, true)),
        b"w:i" => f.cursiva = Some(valor_booleano(e, true)),
        b"w:rFonts" => {
            // ascii manda; si no trae, hAnsi. Las referencias al
            // tema (asciiTheme) se dejan vacías: el registro de
            // fuentes resuelve a la familia por defecto.
            let nombre = atributo(e, b"w:ascii")
                .or_else(|| atributo(e, b"w:hAnsi"))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if let Some(n) = nombre {
                f.fuente = Some(n);
            }
        }
        b"w:u" => {
            // <w:u/> o w:val="single" es subrayado; "none" no.
            let val = atributo(e, b"w:val").unwrap_or_else(|| "single".to_string());
            f.subrayado = Some(val != "none" && val != "nil");
        }
        b"w:sz" => {
            if let Some(v) = atributo(e, b"w:val") {
                if let Ok(mitad) = v.parse::<f32>() {
                    f.tamano_pt = Some(mitad / 2.0);
                }
            }
        }
        b"w:color" => {
            if let Some(v) = atributo(e, b"w:val") {
                if v.len() == 6 && v.chars().all(|c| c.is_ascii_hexdigit()) {
                    f.color = Some(v);
                }
            }
        }
        b"w:vertAlign" => {
            if let Some(v) = atributo(e, b"w:val") {
                if v == "superscript" {
                    f.superindice = Some(true);
                }
            }
        }
        _ => {}
    }
}

/// Lee un elemento de propiedades de párrafo (w:jc, w:spacing,
/// w:ind) y lo aplica al formato. Vale para eventos Start y Empty.
pub(crate) fn leer_ppr_elemento(
    nombre: &[u8],
    e: &BytesStart,
    f: &mut FormatoParrafo,
) {
    match nombre {
        b"w:jc" => {
            if let Some(v) = atributo(e, b"w:val") {
                f.alineacion = Some(match v.as_str() {
                    "center" => Alineacion::Centro,
                    "right" => Alineacion::Derecha,
                    "both" => Alineacion::Justificado,
                    _ => Alineacion::Izquierda,
                });
            }
        }
        b"w:spacing" => {
            if let Some(v) = atributo(e, b"w:before") {
                if let Ok(t) = v.parse::<f32>() {
                    f.espacio_antes_pt = Some(t / 20.0);
                }
            }
            if let Some(v) = atributo(e, b"w:after") {
                if let Ok(t) = v.parse::<f32>() {
                    f.espacio_despues_pt = Some(t / 20.0);
                }
            }
            if let Some(v) = atributo(e, b"w:line") {
                if let Ok(n) = v.parse::<f32>() {
                    let regla = atributo(e, b"w:lineRule").unwrap_or_default();
                    if regla.is_empty() || regla == "auto" {
                        f.interlineado = Some(n / 240.0);
                    }
                }
            }
        }
        b"w:ind" => {
            if let Some(v) = atributo(e, b"w:left") {
                if let Ok(t) = v.parse::<f32>() {
                    f.sangria_izq_pt = Some(t / 20.0);
                }
            }
            if let Some(v) = atributo(e, b"w:hanging") {
                if let Ok(t) = v.parse::<f32>() {
                    f.sangria_colgante_pt = Some(t / 20.0);
                }
            }
            if let Some(v) = atributo(e, b"w:firstLine") {
                if let Ok(t) = v.parse::<f32>() {
                    f.sangria_primera_linea_pt = Some(t / 20.0);
                }
            }
        }
        b"w:contextualSpacing" => {
            f.contextual_spacing = Some(true);
        }
        _ => {}
    }
}

/// Valor de un atributo, como texto.
pub(crate) fn atributo(e: &BytesStart, nombre: &[u8]) -> Option<String> {
    for a in e.attributes().flatten() {
        if a.key.as_ref() == nombre {
            return a.unescape_value().ok().map(|v| v.into_owned());
        }
    }
    None
}

/// Un elemento como w:b puede venir con w:val="false". Si no trae
/// valor, significa verdadero.
pub(crate) fn valor_booleano(e: &BytesStart, por_defecto: bool) -> bool {
    match atributo(e, b"w:val") {
        Some(v) => !(v == "false" || v == "0" || v == "off"),
        None => por_defecto,
    }
}
