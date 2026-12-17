//! Reconstruccion listas (v0.41, punto 5).
//!
//! Código movido sin cambios desde src/reconstruccion.rs; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use crate::config::Config;
use crate::lineas::{Linea, segmentos_de_linea, texto_linea};
use crate::pdf_entrada::Fragmento;
use crate::documento_logico::ElementoFila;

pub(crate) fn fila_con_huecos(
    lista: &[&crate::pdf_entrada::ImagenExtraida],
    fila: Vec<(usize, f32, f32, Option<String>)>,
) -> Vec<ElementoFila> {
    let mut pares: Vec<(f32, f32, ElementoFila)> = lista
        .iter()
        .zip(fila.into_iter())
        .map(|(img, t)| (img.x, img.ancho_pt, ElementoFila::de_imagen(t)))
        .collect();
    pares.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut x1_prev = f32::NEG_INFINITY;
    for (x, ancho, el) in pares.iter_mut() {
        let hueco = if x1_prev.is_finite() {
            (*x - x1_prev).max(0.0)
        } else {
            0.0
        };
        el.fijar_hueco(hueco);
        x1_prev = *x + *ancho;
    }
    pares.into_iter().map(|(_, _, el)| el).collect()
}

/// (v0.61, R18) Inicio de una entrada de bibliografía: el texto
/// empieza por «[dígitos]» («[1]», «[14]», «[52]»). Es el marcador
/// de una lista de referencias, no un ítem de lista numerada.
pub(crate) fn es_inicio_referencia_texto(t: &str) -> bool {
    let t = t.trim_start();
    if !t.starts_with('[') {
        return false;
    }
    let b = t.as_bytes();
    let mut i = 1usize;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    i > 1 && i < b.len() && b[i] == b']'
}

/// (v0.61, R18) Inicio de una entrada de bibliografía: la línea
/// empieza por «[dígitos]» («[1]», «[14]», «[52]»). Es el marcador
/// de una lista de referencias, no un ítem de lista numerada.
pub(crate) fn es_inicio_referencia(linea: &Linea, config: &Config) -> bool {
    es_inicio_referencia_texto(&texto_linea(linea, config))
}

/// Un bloque del documento reconstruido.

// (v0.36) Este grupo vive ahora en `crate::lineas`.
/// Marcador de lista al inicio de una línea.
pub(crate) struct Marcador {
    pub(crate) numerada: bool,
    /// Último componente (v0.60, R13: queda por compatibilidad con
    /// el código que solo mira un número; la continuidad usa
    /// `componentes`). Solo lo leen los tests.
    #[allow(dead_code)]
    pub(crate) valor: Option<u32>,
    /// Componentes de una numeración compuesta («2.1» → [2, 1];
    /// «1.2.3» → [1, 2, 3]). Vacío en viñetas; un solo elemento en
    /// marcadores simples. `valor` es siempre el último componente,
    /// por compatibilidad con el código que solo mira un número.
    /// (v0.60, R13)
    pub(crate) componentes: Vec<u32>,
    /// Caracteres del marcador (sin el espacio posterior).
    pub(crate) ancho: usize,
    /// (v0.94, R149) Carácter de viñeta medido, normalizado
    /// (F0B7→•, F0A7→▪, 0x7F→•); None en numeradas.
    pub(crate) vineta: Option<char>,
}

pub(crate) fn romano_a_numero(s: &str) -> Option<u32> {
    // (v0.45, WC) Solo numerales romanos CANÓNICOS: la suma ingenua
    // aceptaba cualquier ristra de [ivxlcdm], y «LIC.» (abreviatura
    // de Licenciado/a) se leía como 149 (L=50, I=1, C=100) y marcaba
    // la línea como ítem numerado. «LIC» no es un numeral válido:
    // la C (centenas) va después de la I (unidades), y el orden de
    // magnitud debe ser decreciente salvo los pares sustractivos
    // (IV IX XL XC CD CM). Se valida la forma canónica
    // M{0,3}(CM|CD|D?C{0,3})(XC|XL|L?X{0,3})(IX|IV|V?I{0,3}) y solo
    // entonces se suma. «IV», «XII», «XVIII» siguen valiendo;
    // «LIC», «CIL», «VIC», «MIL» (en minúscula o mayúscula) ya no.
    if !es_romano_canonico(s) {
        return None;
    }
    let valor = |c: char| match c.to_ascii_lowercase() {
        'i' => Some(1),
        'v' => Some(5),
        'x' => Some(10),
        'l' => Some(50),
        'c' => Some(100),
        'd' => Some(500),
        'm' => Some(1000),
        _ => None,
    };
    let mut total = 0u32;
    let mut anterior = 0u32;
    for c in s.chars().rev() {
        let v = valor(c)?;
        if v < anterior {
            total = total.saturating_sub(v);
        } else {
            total += v;
        }
        anterior = v;
    }
    if total > 0 {
        Some(total)
    } else {
        None
    }
}

/// ¿Es `s` un numeral romano en forma canónica (1-3999)?
/// Implementación manual de
/// ^M{0,3}(CM|CD|D?C{0,3})(XC|XL|L?X{0,3})(IX|IV|V?I{0,3})$:
/// cada grupo de magnitud va en su sitio (millares, centenas,
/// decenas, unidades) y dentro de cada grupo solo valen sus
/// símbolos y un único par sustractivo. Insensible a mayúsculas.
fn es_romano_canonico(s: &str) -> bool {
    let b: Vec<u8> = s.bytes().map(|c| c.to_ascii_lowercase()).collect();
    let n = b.len();
    if n == 0 {
        return false;
    }
    let mut i = 0usize;
    // Millares: M{0,3}.
    let mut c = 0;
    while i < n && b[i] == b'm' && c < 3 {
        i += 1;
        c += 1;
    }
    // Centenas: CM | CD | D?C{0,3}.
    if i + 1 < n && b[i] == b'c' && (b[i + 1] == b'm' || b[i + 1] == b'd') {
        i += 2;
    } else {
        if i < n && b[i] == b'd' {
            i += 1;
        }
        let mut c = 0;
        while i < n && b[i] == b'c' && c < 3 {
            i += 1;
            c += 1;
        }
    }
    // Decenas: XC | XL | L?X{0,3}.
    if i + 1 < n && b[i] == b'x' && (b[i + 1] == b'c' || b[i + 1] == b'l') {
        i += 2;
    } else {
        if i < n && b[i] == b'l' {
            i += 1;
        }
        let mut c = 0;
        while i < n && b[i] == b'x' && c < 3 {
            i += 1;
            c += 1;
        }
    }
    // Unidades: IX | IV | V?I{0,3}.
    if i + 1 < n && b[i] == b'i' && (b[i + 1] == b'x' || b[i + 1] == b'v') {
        i += 2;
    } else {
        if i < n && b[i] == b'v' {
            i += 1;
        }
        let mut c = 0;
        while i < n && b[i] == b'i' && c < 3 {
            i += 1;
            c += 1;
        }
    }
    i == n
}

pub(crate) fn marcador_de_linea(linea: &Linea, config: &Config) -> Option<Marcador> {
    let texto = texto_linea(linea, config);
    let t = texto.trim_start();
    let mut chars = t.chars();
    let primero = chars.next()?;
    // Viñeta: • ◦ ▪ ▸ – — - * · y los caracteres de viñeta del área de
    // uso privado que usan Word/LibreOffice en sus PDF (U+F0B7, U+F0A7),
    // más U+007F: reportlab escribe • como byte 0x7F (WinAnsi).
    if matches!(
        primero,
        '•' | '◦' | '▪' | '▸' | '–' | '—' | '-' | '*' | '·' | '\u{f0b7}' | '\u{f0a7}' | '\u{7f}'
    ) {
        let segundo = chars.next();
        if segundo.is_none() || segundo.map(|c| c.is_whitespace()).unwrap_or(false) {
            return Some(Marcador {
                numerada: false,
                valor: None,
                componentes: Vec::new(),
                ancho: 1,
                vineta: Some(match primero {
                    '\u{f0b7}' | '\u{7f}' => '•',
                    '\u{f0a7}' => '▪',
                    c => c,
                }),
            });
        }
        return None;
    }
    // Numerada compuesta (v0.60, R13): «2.1.» / «1.2.3)» — hasta 3
    // componentes de ≤3 dígitos, separados por '.', terminados en '.'
    // o ')' y seguidos de espacio o fin de línea. Antes de la rama
    // simple: sin ella, «2.1 Subpunto» se leía como dígitos 2 y el
    // resto «.1 Subpunto» no era vacío, así que devolvía None y el
    // sub-ítem caía a párrafo normal con el número como texto
    // literal. Guardas: tamaño de cuerpo (<13 pt; un «2.1» a tamaño
    // de título es un número de sección, no un sub-ítem) y etiqueta
    // seguida de espacio y texto. Un decimal («3.14 metros») no
    // casa: tras el segundo componente no viene '.' ni ')'.
    if linea.tamano < 13.0 {
        let b = t.as_bytes();
        let mut idx = 0usize;
        let mut componentes: Vec<u32> = Vec::new();
        let mut compuesto: Option<Marcador> = None;
        while idx < b.len() && componentes.len() < 3 {
            let ini = idx;
            while idx < b.len() && b[idx].is_ascii_digit() {
                idx += 1;
            }
            let n_dig = idx - ini;
            if n_dig == 0 || n_dig > 3 {
                break;
            }
            let valor: u32 = match t[ini..idx].parse() {
                Ok(v) => v,
                Err(_) => break,
            };
            componentes.push(valor);
            if idx < b.len() && b[idx] == b'.' {
                if idx + 1 < b.len() && b[idx + 1].is_ascii_digit() {
                    idx += 1;
                    continue;
                }
                if componentes.len() >= 2 {
                    let resto = &t[idx + 1..];
                    if resto.is_empty() || resto.starts_with(char::is_whitespace) {
                        compuesto = Some(Marcador {
                            numerada: true,
                            valor: componentes.last().copied(),
                            componentes: componentes.clone(),
                            ancho: idx + 1,
                            vineta: None,
                        });
                    }
                }
                break;
            }
            if idx < b.len() && b[idx] == b')' {
                if componentes.len() >= 2 {
                    let resto = &t[idx + 1..];
                    if resto.is_empty() || resto.starts_with(char::is_whitespace) {
                        compuesto = Some(Marcador {
                            numerada: true,
                            valor: componentes.last().copied(),
                            componentes: componentes.clone(),
                            ancho: idx + 1,
                            vineta: None,
                        });
                    }
                }
                break;
            }
            break;
        }
        if let Some(m) = compuesto {
            return Some(m);
        }
    }
    // Numerada: dígitos + '.' o ')'.
    let mut digitos = String::new();
    let mut i = 0;
    for c in t.chars() {
        if c.is_ascii_digit() && digitos.len() < 3 {
            digitos.push(c);
            i += 1;
        } else {
            break;
        }
    }
    if !digitos.is_empty() {
        let resto = &t[i..];
        if let Some(r) = resto
            .strip_prefix('.')
            .or_else(|| resto.strip_prefix(')'))
        {
            if r.is_empty() || r.starts_with(char::is_whitespace) {
                return Some(Marcador {
                    numerada: true,
                    valor: digitos.parse().ok(),
                    componentes: digitos.parse().ok().into_iter().collect(),
                    ancho: i + 1,
                    vineta: None,
                });
            }
        }
    }
    // Letra sola: "a." / "b)".
    if primero.is_ascii_alphabetic() {
        let resto = &t[1..];
        if let Some(r) = resto
            .strip_prefix('.')
            .or_else(|| resto.strip_prefix(')'))
        {
            if r.is_empty() || r.starts_with(char::is_whitespace) {
                let valor =
                    (primero.to_ascii_lowercase() as u32).saturating_sub('a' as u32) + 1;
                return Some(Marcador {
                    numerada: true,
                    valor: Some(valor),
                    componentes: vec![valor],
                    ancho: 2,
                    vineta: None,
                });
            }
        }
    }
    // Romano: "iv." / "II)" — solo si se lee como número romano válido.
    let mut romano = String::new();
    for c in t.chars() {
        if "ivxlcdmIVXLCDM".contains(c) && romano.len() < 5 {
            romano.push(c);
        } else {
            break;
        }
    }
    if romano.len() >= 2 {
        let resto = &t[romano.len()..];
        if let Some(r) = resto
            .strip_prefix('.')
            .or_else(|| resto.strip_prefix(')'))
        {
            if (r.is_empty() || r.starts_with(char::is_whitespace))
                && romano_a_numero(&romano).is_some()
            {
                return Some(Marcador {
                    numerada: true,
                    valor: romano_a_numero(&romano),
                    componentes: romano_a_numero(&romano).into_iter().collect(),
                    ancho: romano.len() + 1,
                    vineta: None,
                });
            }
        }
    }
    None
}

/// Quita el marcador del inicio de una línea (clonada).
pub(crate) fn quitar_marcador(linea: &Linea, ancho: usize) -> Linea {
    let mut l = linea.clone();
    let mut por_quitar = ancho;
    let mut frags: Vec<Fragmento> = Vec::new();
    for mut frag in l.fragmentos.drain(..) {
        if por_quitar > 0 {
            let n = frag.texto.chars().count();
            if n <= por_quitar {
                por_quitar -= n;
                continue; // fragmento entero era el marcador
            }
            let resto: String = frag.texto.chars().skip(por_quitar).collect();
            frag.texto = resto.trim_start().to_string();
            por_quitar = 0;
        }
        frags.push(frag);
    }
    l.fragmentos = frags;
    if let Some(prim) = l.fragmentos.first() {
        l.x = prim.x;
    }
    l
}

/// Parte una línea de lista en un ítem por columna cuando trae
/// varias columnas de lista en la misma base (v0.43, punto 12).
///
/// Diagnóstico (Cosmos, página «Autores»): la lista va en dos
/// columnas lado a lado (15 filas × 2 nombres) y cada fila llega
/// como UNA línea — un solo renglón con dos viñetas — porque el
/// detector de columnas (`detectar_banda_columnas`) rechaza la
/// banda cuando ambos lados comparten las bases: las filas de una
/// tabla también las comparten, y la guarda no las distingue de
/// dos columnas de texto. La línea salía como un solo ítem con los
/// dos nombres juntos («Antxón Alberdi (coord.) • Martín
/// Guerrero»): faltaba el espacio — la separación de columnas —
/// entre nombres, y la lista empezaba pegada al párrafo
/// introductorio como si fuera parte de ella.
///
/// Regla general (vale para cualquier PDF, no solo para el Cosmos):
/// una línea que empieza con marcador de lista y se parte en dos o
/// más segmentos (hueco ≥ `hueco_segmento_min_pt`) es un ítem por
/// segmento, SI cada segmento empieza con su propio marcador. Si
/// algún segmento no trae marcador, no se parte: una viñeta con una
/// nota al margen en la misma base no son dos ítems. Cada ítem
/// conserva la base de la fila (misma y) y su x propia, así que el
/// agrupado posterior los trata como ítems seguidos de la misma
/// lista (mismo numId en viñetas; en numeradas, el valor de cada
/// marcador manda en la continuidad, como siempre).
pub(crate) fn partir_lineas_lista_multisegmento(
    lineas: &[Linea],
    config: &Config,
) -> Vec<Linea> {
    let mut out: Vec<Linea> = Vec::with_capacity(lineas.len());
    for linea in lineas {
        // Solo líneas que empiezan con marcador de lista.
        if marcador_de_linea(linea, config).is_none() {
            out.push(linea.clone());
            continue;
        }
        let segmentos = segmentos_de_linea(linea, config.hueco_segmento_min_pt);
        if segmentos.len() < 2 {
            out.push(linea.clone());
            continue;
        }
        // Cada segmento debe empezar con su propio marcador; si
        // alguno no lo trae, la línea queda como estaba.
        let mut sublineas: Vec<Linea> = Vec::with_capacity(segmentos.len());
        let mut vale = true;
        for (_, frags) in &segmentos {
            let sub = Linea {
                fragmentos: frags.clone(),
                x: frags[0].x,
                y: linea.y,
                tamano: linea.tamano,
                capitular: None,
            };
            if marcador_de_linea(&sub, config).is_none() {
                vale = false;
                break;
            }
            sublineas.push(sub);
        }
        if vale {
            out.extend(sublineas);
        } else {
            out.push(linea.clone());
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TipoLista {
    Vineta,
    Numerada,
}

/// Estado de las listas de una página (para numerar grupos).
#[derive(Debug, Default)]
pub(crate) struct EstadoListas {
    pub(crate) ultimo_tipo: Option<TipoLista>,
    /// Componentes del último ítem numerado del grupo actual
    /// (vacío = no hay grupo numerado activo). (v0.60, R13)
    pub(crate) ultimo_comp: Vec<u32>,
    /// Último valor visto en cada nivel del grupo actual (para
    /// comprobar que el prefijo padre de un sub-ítem existe y para
    /// la continuidad al volver a un nivel superior). Los niveles
    /// más hondos que el ítem actual se ponen a None: sus valores
    /// quedaron obsoletos. (v0.60, R13)
    pub(crate) ultimos_nivel: [Option<u32>; 3],
    /// Primer valor visto en cada nivel del grupo actual (para el
    /// startOverride por nivel). Se reinicia al empezar un grupo
    /// nuevo. (v0.60, R13)
    pub(crate) primeros: [Option<u32>; 3],
    /// Siguiente numId para un grupo nuevo (numerado o de viñetas:
    /// desde v0.94, R149, cada grupo de viñetas lleva su numId para
    /// conservar su marcador medido; el 1 queda para viñetas sin
    /// medir de otros caminos).
    pub(crate) siguiente_num_id: u32,
    /// (v0.94, R149) numId del grupo de viñetas actual (0 = ninguno).
    pub(crate) ultimo_num_id_vineta: u32,
    /// (v0.94, R149) Marcador medido por nivel del grupo actual:
    /// si en el mismo nivel cambia el marcador («-» y luego
    /// «▪» sin texto entre medias), es otra lista.
    pub(crate) vinetas_nivel: [Option<char>; 9],
    /// x del marcador del primer ítem del grupo actual (para niveles).
    pub(crate) x_base: f32,
}

/// ¿Es este marcador un ítem de lista real? (v0.60, R13) Las
/// viñetas y los marcadores simples siempre lo son. Un marcador
/// compuesto («2.1») solo lo es si su prefijo padre existe en el
/// grupo numerado actual (un «2.1» sin un «2.» previo no es
/// sub-ítem) y si el nivel de la etiqueta no discrepa del de la
/// sangría en más de 1 (si discrepan más, es un número de sección
/// o un decimal con pinta de lista, no un sub-ítem). En ambos casos
/// la línea se deja como texto normal.
pub(crate) fn es_item_valido(
    marcador: &Marcador,
    linea: &Linea,
    estado: &EstadoListas,
) -> bool {
    if !marcador.numerada || marcador.componentes.len() < 2 {
        return true;
    }
    let c = &marcador.componentes;
    if estado.ultimo_tipo != Some(TipoLista::Numerada) {
        return false;
    }
    for (n, v) in c[..c.len() - 1].iter().enumerate() {
        if estado.ultimos_nivel[n] != Some(*v) {
            return false;
        }
    }
    let nivel_etiqueta = c.len() - 1;
    let nivel_sangria =
        (((linea.x - estado.x_base) / 36.0).round() as i32).clamp(0, 8) as usize;
    nivel_etiqueta.abs_diff(nivel_sangria) <= 1
}

/// Espacio después de un párrafo que termina: el hueco hasta la
/// siguiente base menos el alto de línea sencillo (1.2 × tamaño).
/// Se limita a [0, 30] pt; -1.0 si no se puede medir.
/// Redondea un espaciado medido (antes/después) al entero de Word
/// más cercano: los valores de Word son enteros o mitades, pero la
/// medición del PDF tiene ruido de ~0.5 pt (cuantización de las
/// baselines y el borde de la tabla que el modelo no descuenta), así
/// que un valor a menos de media unidad de un entero se toma como ese
/// entero (en el empate exacto, el par más cercano: 14.5 -> 14).
/// Un valor genuinamente a media unidad (p. ej. 6.5) queda en el
/// entero par más cercano; es el precio de absorber el ruido.
pub(crate) fn redondear_espaciado(v: f32) -> f32 {
    redondear_espaciado_tope(v, 30.0)
}

/// Como redondear_espaciado, pero con tope de 72 pt: los huecos
/// alrededor de una imagen en una portada o una diapositiva son
/// reales y grandes (40-60 pt); el tope de 30 pt los recortaría y
/// la página saldría más compacta que el original (v0.19).
pub(crate) fn redondear_espaciado_amplio(v: f32) -> f32 {
    redondear_espaciado_tope(v, 72.0)
}

pub(crate) fn redondear_espaciado_tope(v: f32, tope: f32) -> f32 {
    if !v.is_finite() {
        return -1.0;
    }
    let bajo = v.floor();
    let frac = v - bajo;
    let entero = if frac < 0.5 {
        bajo
    } else if frac > 0.5 {
        bajo + 1.0
    } else if (bajo as i64) % 2 == 0 {
        bajo
    } else {
        bajo + 1.0
    };
    entero.clamp(0.0, tope)
}

/// Espacio después de un párrafo: el hueco hasta la base siguiente
/// menos el paso de renglón medido DEL PÁRRAFO QUE SE CIERRA
/// (`paso_prev_pt`, el mismo que el escritor emite como su
/// interlineado), menos la diferencia de ascenso cuando la línea
/// siguiente es de otro tamaño (un título más grande deja más hueco
/// arriba) y menos el margen superior de celda (1 pt) cuando lo que
/// sigue es una tabla. (v0.55) Antes se restaba el factor del
/// documento × tamaño: el factor es un MÍNIMO de la página y
/// subestimaba el paso real del párrafo, así que el después salía
/// demasiado grande y se pagaba ENCIMA del paso que Word ya aplica
/// entre renglones (doble conteo: el Chromium perdía 5 páginas por
/// esto). Sin paso medido (párrafo de una sola línea), vale el factor
/// del documento. El paso medido es el que hace exactos los valores:
/// con el 1.2× fijo salían 6.85 en vez de 6 y 9.85 en vez de 8.
pub(crate) fn despues_de(
    hueco: f32,
    tam_prev: f32,
    tam_siguiente: f32,
    paso_prev_pt: f32,
    factor_paso: f32,
    siguiente_es_tabla: bool,
) -> f32 {
    let paso = if paso_prev_pt > 0.0 {
        paso_prev_pt
    } else {
        // (v0.84, R116) Sin paso medido el párrafo es de una línea
        // y el escritor emite interlineado sencillo (auto), que
        // rinde ~1,15× el tamaño, no el factor del documento
        // (p. ej. 1,5). Restar el factor completo dejaba el
        // «después» corto y el bloque siguiente subía ~12 pt en
        // un título de 34 pt. El paso que se resta es el que se
        // rinde.
        // Guarda medida: solo con interlineado de documento
        // holgado (≥1,45) y párrafo grande (≥15 pt: título/subtítulo; en cuerpo denso o demo regresaba medido); con factor ~1,2 el sencillo rendido
        // ya coincide y tocarlo regresaba el documento denso
        // (orden 68,2→67,3 % medido en v0.84).
        if factor_paso >= 1.45 && tam_prev >= 15.0 {
            factor_paso.min(1.2) * tam_prev.max(6.0)
        } else {
            factor_paso * tam_prev.max(6.0)
        }
    };
    let mut d = hueco - paso - 0.9 * (tam_siguiente - tam_prev);
    if siguiente_es_tabla {
        d -= 1.0;
    }
    redondear_espaciado(d)
}

/// Espacio ANTES de un párrafo que sigue a una tabla: el hueco desde
/// la última base de la tabla menos el descenso de su renglón, el
/// margen inferior de celda (1 pt) y el ascenso del párrafo que
/// empieza. (El hueco tras una tabla no es el después de la tabla:
/// las tablas no llevan después; es el antes del párrafo.)
pub(crate) fn antes_tras_tabla(hueco: f32, tam_prev: f32, tam_siguiente: f32) -> f32 {
    let d = hueco - 0.212 * tam_prev.max(6.0) - 1.0 - 0.905 * tam_siguiente.max(6.0);
    redondear_espaciado(d)
}

#[cfg(test)]
mod pruebas_listas {
    use super::*;

    fn fragmento(texto: &str, x: f32, y: f32, tamano: f32, ancho: f32) -> Fragmento {
        Fragmento {
            texto: texto.to_string(),
            x,
            y,
            tamano,
            negrita: false,
            cursiva: false,
            ancho,
            color: None,
            fuente: String::new(),
            enlace: None,
            enlace_interno: None,
            angulo: 0.0,
            vertical: false,
            nota_pie: None,
            subrayado: false,
            tachado: false,
            orden: 0,
            desplazamiento: 0.0,
            resaltado: None,
            mcid: None,
            orden_estructura: None,
            rol_estructura: None,
            lang: None,
            campo_formulario: None,
            de_ocr: false,
            artefacto: None,
            glifos_x: Vec::new(),
        }
    }

    fn linea(frags: Vec<Fragmento>, y: f32, tamano: f32) -> Linea {
        let x = frags[0].x;
        Linea {
            fragmentos: frags,
            x,
            y,
            tamano,
            capitular: None,
        }
    }

    #[test]
    fn fila_con_dos_vinetas_se_parte_en_dos_items() {
        // La fila de «Autores» del Cosmos: dos viñetas en la misma
        // base, una por columna.
        let config = Config::default();
        let l = linea(
            vec![
                fragmento("•", 230.0, 316.0, 10.29, 4.0),
                fragmento("Antxón", 239.0, 316.0, 10.29, 30.0),
                fragmento("Alberdi", 271.0, 316.0, 10.29, 30.0),
                fragmento("(coord.)", 303.0, 316.0, 10.29, 32.0),
                fragmento("•", 407.0, 316.0, 10.29, 4.0),
                fragmento("Martín", 415.0, 316.0, 10.29, 28.0),
                fragmento("Guerrero", 446.0, 316.0, 10.29, 37.0),
            ],
            316.0,
            10.29,
        );
        let partidas = partir_lineas_lista_multisegmento(&[l], &config);
        assert_eq!(partidas.len(), 2, "dos ítems, uno por columna");
        assert_eq!(texto_linea(&partidas[0], &config), "• Antxón Alberdi (coord.)");
        assert_eq!(texto_linea(&partidas[1], &config), "• Martín Guerrero");
        // Misma base, x propia de cada columna.
        assert!((partidas[0].y - 316.0).abs() < 0.01);
        assert!((partidas[1].y - 316.0).abs() < 0.01);
        assert!((partidas[0].x - 230.0).abs() < 0.01);
        assert!((partidas[1].x - 407.0).abs() < 0.01);
    }

    #[test]
    fn fila_numerada_de_dos_columnas_tambien_se_parte() {
        let config = Config::default();
        let l = linea(
            vec![
                fragmento("1.", 100.0, 200.0, 11.0, 12.0),
                fragmento("Paso", 118.0, 200.0, 11.0, 25.0),
                fragmento("2.", 300.0, 200.0, 11.0, 12.0),
                fragmento("Otro", 318.0, 200.0, 11.0, 25.0),
            ],
            200.0,
            11.0,
        );
        let partidas = partir_lineas_lista_multisegmento(&[l], &config);
        assert_eq!(partidas.len(), 2);
        assert_eq!(texto_linea(&partidas[0], &config), "1. Paso");
        assert_eq!(texto_linea(&partidas[1], &config), "2. Otro");
    }

    #[test]
    fn vineta_con_nota_al_margen_sin_marcador_no_se_parte() {
        // Un ítem con una nota en otra columna de la misma base no
        // son dos ítems: el segundo segmento no trae marcador.
        let config = Config::default();
        let l = linea(
            vec![
                fragmento("•", 100.0, 200.0, 11.0, 4.0),
                fragmento("Texto", 110.0, 200.0, 11.0, 30.0),
                fragmento("Nota", 400.0, 200.0, 11.0, 25.0),
            ],
            200.0,
            11.0,
        );
        let partidas = partir_lineas_lista_multisegmento(&[l], &config);
        assert_eq!(partidas.len(), 1);
        assert_eq!(texto_linea(&partidas[0], &config), "• Texto Nota");
    }

    #[test]
    fn linea_sin_marcador_o_de_un_solo_segmento_no_se_toca() {
        let config = Config::default();
        let normal = linea(
            vec![
                fragmento("Texto", 100.0, 200.0, 11.0, 30.0),
                fragmento("corrido", 135.0, 200.0, 11.0, 40.0),
            ],
            200.0,
            11.0,
        );
        assert_eq!(
            partir_lineas_lista_multisegmento(&[normal], &config).len(),
            1
        );
        let una_vineta = linea(
            vec![
                fragmento("•", 100.0, 200.0, 11.0, 4.0),
                fragmento("Solo", 110.0, 200.0, 11.0, 25.0),
            ],
            200.0,
            11.0,
        );
        let partidas = partir_lineas_lista_multisegmento(&[una_vineta], &config);
        assert_eq!(partidas.len(), 1);
        assert_eq!(texto_linea(&partidas[0], &config), "• Solo");
    }

    #[test]
    fn romano_canonico_acepta_los_de_lista_y_rechaza_abreviaturas() {
        // Numerales reales de lista (canónicos): siguen siendo marcadores.
        for (s, v) in [
            ("i", 1),
            ("ii", 2),
            ("iii", 3),
            ("iv", 4),
            ("v", 5),
            ("vi", 6),
            ("ix", 9),
            ("x", 10),
            ("xii", 12),
            ("xiv", 14),
            ("xviii", 18),
            ("xix", 19),
            ("xx", 20),
            ("xl", 40),
            ("xc", 90),
            ("cd", 400),
            ("cm", 900),
            ("m", 1000),
            ("mmxxiv", 2024),
        ] {
            assert_eq!(romano_a_numero(s), Some(v), "s={s}");
            assert_eq!(romano_a_numero(&s.to_ascii_uppercase()), Some(v), "s={s}");
        }
        // Ristras con letras romanas que NO son numerales canónicos:
        // la magnitud crece donde no debe (la C de «LIC» va tras la I).
        // Son abreviaturas o palabras («LIC.» = Licenciado/a).
        for s in ["lic", "cil", "vic", "dil", "mil", "ic", "il", "id", "vx", "iiii", "vv", ""] {
            assert_eq!(romano_a_numero(s), None, "s={s}");
        }
    }

    #[test]
    fn lic_no_es_marcador_de_lista() {
        // El cierre del padrón: «LIC. MARÍA DE LOURDES...» no es un
        // ítem numerado 149; «LIC.» es la abreviatura del título.
        let config = Config::default();
        let l = linea(
            vec![
                fragmento("LIC.", 86.2, 602.2, 13.0, 24.4),
                fragmento("MARÍA", 114.1, 602.2, 13.0, 42.1),
            ],
            602.2,
            13.0,
        );
        assert!(marcador_de_linea(&l, &config).is_none());
        // Y un romano real sí sigue siendo marcador.
        let real = linea(
            vec![fragmento("IV.", 100.0, 200.0, 11.0, 20.0)],
            200.0,
            11.0,
        );
        let m = marcador_de_linea(&real, &config).expect("IV. es marcador");
        assert!(m.numerada);
        assert_eq!(m.valor, Some(4));
    }

    #[test]
    fn vineta_0x7f_es_marcador() {
        // (v0.61, R19) reportlab escribe • como byte 0x7F (WinAnsi):
        // una línea que empieza por U+007F seguida de espacio es viñeta.
        let config = Config::default();
        let l = linea(
            vec![fragmento("\u{7f} Frenos: las pastillas", 72.0, 100.0, 11.0, 120.0)],
            100.0,
            11.0,
        );
        let m = marcador_de_linea(&l, &config).expect("0x7F es viñeta");
        assert!(!m.numerada);
        assert_eq!(m.ancho, 1);
        // U+007F en medio del texto no es marcador: solo manda el
        // primer carácter de la línea.
        let l = linea(
            vec![fragmento("Texto \u{7f} más", 72.0, 100.0, 11.0, 80.0)],
            100.0,
            11.0,
        );
        assert!(marcador_de_linea(&l, &config).is_none());
    }

    #[test]
    fn marcador_compuesto_dos_y_tres_niveles() {
        // (v0.60, R13) «2.1» y «1.2.3» son marcadores con sus
        // componentes y su ancho; el valor es el último componente.
        let config = Config::default();
        let l = linea(
            vec![fragmento("2.1. Subpunto", 72.0, 100.0, 11.0, 80.0)],
            100.0,
            11.0,
        );
        let m = marcador_de_linea(&l, &config).expect("2.1. es marcador");
        assert!(m.numerada);
        assert_eq!(m.valor, Some(1));
        assert_eq!(m.componentes, vec![2, 1]);
        assert_eq!(m.ancho, 4);
        let l = linea(
            vec![fragmento("1.2.3) Texto", 72.0, 100.0, 11.0, 80.0)],
            100.0,
            11.0,
        );
        let m = marcador_de_linea(&l, &config).expect("1.2.3) es marcador");
        assert_eq!(m.componentes, vec![1, 2, 3]);
        assert_eq!(m.ancho, 6);
        // Simple sigue siendo de un componente.
        let l = linea(
            vec![fragmento("2. Punto", 36.0, 100.0, 11.0, 60.0)],
            100.0,
            11.0,
        );
        let m = marcador_de_linea(&l, &config).expect("2. es marcador");
        assert_eq!(m.componentes, vec![2]);
        assert_eq!(m.ancho, 2);
    }

    #[test]
    fn decimal_y_ano_no_son_marcador_compuesto() {
        // «3.14 metros» es un decimal (tras el segundo componente
        // no viene '.' ni ')') y «2026.» tiene 4 dígitos: ninguno
        // es sub-ítem de lista.
        let config = Config::default();
        for texto in ["3.14 metros", "2026. Año nuevo", "1.25 kg"] {
            let l = linea(
                vec![fragmento(texto, 36.0, 100.0, 11.0, 80.0)],
                100.0,
                11.0,
            );
            assert!(
                marcador_de_linea(&l, &config).is_none(),
                "{texto} no es marcador"
            );
        }
    }

    #[test]
    fn compuesto_a_tamano_titulo_no_es_marcador() {
        // (v0.60, R13) Un «2.1» a 13 pt es un número de sección,
        // no un sub-ítem: la sonda compuesta exige cuerpo <13 pt.
        let config = Config::default();
        let l = linea(
            vec![fragmento("2.1 Sección", 36.0, 100.0, 13.0, 80.0)],
            100.0,
            13.0,
        );
        assert!(marcador_de_linea(&l, &config).is_none());
    }

    #[test]
    fn es_item_valido_exige_padre_y_acuerdo_con_la_sangria() {
        // (v0.60, R13) Grupo actual «2.» (x_base 36): «2.1» a +36
        // es válido; «3.1» no tiene padre; «2.1.1» a x=36 discrepa
        // del nivel de la etiqueta en 2 y tampoco vale.
        let config = Config::default();
        let mut estado = EstadoListas {
            ultimo_tipo: Some(TipoLista::Numerada),
            ultimo_comp: vec![2],
            ultimos_nivel: [Some(2), None, None],
            primeros: [Some(2), None, None],
            siguiente_num_id: 3,
            ultimo_num_id_vineta: 0,
            vinetas_nivel: [None; 9],
            x_base: 36.0,
        };
        let valido = |texto: &str, x: f32, estado: &EstadoListas| {
            let l = linea(
                vec![fragmento(texto, x, 100.0, 11.0, 80.0)],
                100.0,
                11.0,
            );
            let m = marcador_de_linea(&l, &config).expect("hay marcador");
            es_item_valido(&m, &l, estado)
        };
        assert!(valido("2.1. Subpunto", 72.0, &estado));
        assert!(!valido("3.1. Subpunto", 72.0, &estado));
        assert!(!valido("2.1.1. Subpunto", 36.0, &estado));
        // Sin grupo numerado activo, un compuesto nunca es ítem.
        estado.ultimo_tipo = None;
        assert!(!valido("2.1. Subpunto", 72.0, &estado));
    }

    #[test]
    fn despues_de_resta_el_paso_medido_del_parrafo() {
        // (v0.55, R2a) Hueco 15,5 pt entre baselines, cuerpo 7 pt con
        // paso medido 10,5 pt: el después es 5,0 — el hueco menos el
        // paso que Word ya aplica entre renglones, no menos el factor
        // del documento.
        assert_eq!(despues_de(15.5, 7.0, 7.0, 10.5, 1.2, false), 5.0);
    }

    #[test]
    fn despues_de_titulo_una_linea_resta_el_sencillo_rendido() {
        // (v0.84, R116) Título de 34 pt de una línea con factor
        // 1,5: se resta 1,2×34 (el sencillo que rinde el
        // escritor), no 1,5×34; el después crece ~10 pt.
        assert_eq!(despues_de(45.8, 34.0, 15.0, 0.0, 1.5, false), 22.0);
        // Cuerpo pequeño: sin cambio (guarda ≥15 pt).
        assert_eq!(despues_de(15.5, 7.0, 7.0, 0.0, 1.5, false), 5.0);
    }

    #[test]
    fn despues_de_sin_paso_medido_usa_el_factor() {
        // Sin paso medido (una sola línea), vale el factor del
        // documento × tamaño, como antes.
        assert_eq!(despues_de(15.5, 7.0, 7.0, 0.0, 1.5, false), 5.0);
    }

    #[test]
    fn despues_de_no_duplica_el_paso() {
        // El caso del Chromium: el factor (mínimo de la página, 1,2)
        // subestima el paso real (10,5 pt). Con la fórmula vieja el
        // después salía 7,1 (15,5 − 8,4); con el paso medido sale 5,0.
        // Ese exceso de 2,1 pt por frontera de párrafo se pagaba
        // encima del paso (doble conteo).
        let con_paso = despues_de(15.5, 7.0, 7.0, 10.5, 1.2, false);
        assert_eq!(con_paso, 5.0);
        assert!(con_paso < despues_de(15.5, 7.0, 7.0, 0.0, 1.2, false));
    }
}
