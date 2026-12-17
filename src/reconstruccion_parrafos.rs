//! Reconstruccion parrafos (v0.41, punto 5).
//!
//! Código movido sin cambios desde src/reconstruccion.rs; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use crate::lineas::{Corrida, Linea, partir_lineas_tamano_mixto, segmentos_de_linea, texto_linea};
use crate::documento_logico::{Bloque, Celda, Estilo, Lista, ParrafoTexto};
use crate::pdf_entrada::Fragmento;
use crate::reconstruccion::canal_dos_columnas;
use crate::reconstruccion_figuras::alineacion_imagen;
use crate::config::Config;
use crate::reconstruccion_listas::{
    EstadoListas, Marcador, TipoLista, despues_de, es_inicio_referencia, es_item_valido,
    marcador_de_linea, partir_lineas_lista_multisegmento, quitar_marcador,
};

/// Pre-pase de capitulares (v0.31): una letra grande sola al inicio
/// de un renglón, cuya base cae en el renglón 2-3 de un párrafo, es la
/// capitular del párrafo (la "E" de "Este volumen...", la "J" de "Juan
/// Sebastián..."): sin este pase, la letra salía como párrafo propio
/// después de la primera línea ("ste volumen..." / "uan Sebastián...")
/// y empujaba el texto fuera del margen izquierdo. La letra se
/// antepone a los fragmentos de la primera línea del párrafo y esa
/// línea se marca con `capitular` (nº de renglones que ocupa, para
/// w:dropCap). Solo letras (no dígitos ni signos), solo si la letra
/// mide ≥1.8× el cuerpo y hay al menos una línea del mismo párrafo por
/// encima: la letra grande de un nombre propio en una sola línea (la
/// "A" de "ANTXÓN") no cumple, porque no hay línea encima.
pub(crate) fn fusionar_capitulares(lineas: &[Linea], config: &Config) -> Vec<Linea> {
    let mut out: Vec<Linea> = lineas.to_vec();
    // Tamaño del cuerpo: mediana de las líneas de cuerpo (< 13 pt).
    let mut tams: Vec<f32> = out
        .iter()
        .filter(|l| l.tamano < 13.0)
        .map(|l| l.tamano)
        .collect();
    if tams.is_empty() {
        return out;
    }
    tams.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let cuerpo = tams[tams.len() / 2];
    if cuerpo <= 0.0 {
        return out;
    }
    let mut i = 0usize;
    while i < out.len() {
        if marcador_de_linea(&out[i], config).is_some() {
            i += 1;
            continue;
        }
        // Primer fragmento de la línea, por x.
        let Some(idx_letra) = out[i]
            .fragmentos
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                a.x.partial_cmp(&b.x)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(k, _)| k)
        else {
            i += 1;
            continue;
        };
        let letra = out[i].fragmentos[idx_letra].clone();
        let texto = letra.texto.trim();
        let es_letra = texto.chars().count() == 1
            && texto.chars().next().map(|c| c.is_alphabetic()).unwrap_or(false);
        if !es_letra || letra.tamano < 1.8 * cuerpo {
            i += 1;
            continue;
        }
        // ¿Puede la letra ser una palabra sola? En español e inglés
        // las únicas palabras de una letra son a/e/i/o/u/y.
        let puede_ser_palabra = matches!(
            texto,
            "a" | "A" | "e" | "E" | "i" | "I" | "o" | "O" | "u" | "U" | "y" | "Y"
        );
        // x del cuerpo de esta línea (el fragmento que sigue a la
        // letra, o la x de la línea si la letra va sola).
        let x_cuerpo = out[i]
            .fragmentos
            .iter()
            .enumerate()
            .filter(|(k, _)| *k != idx_letra)
            .map(|(_, f)| f.x)
            .fold(f32::INFINITY, f32::min);
        let x_cuerpo = if x_cuerpo.is_finite() {
            x_cuerpo
        } else {
            out[i].x
        };
        // Camina hacia arriba buscando la primera línea del párrafo:
        // mismo tamaño de cuerpo (±2 pt), mismo x (±10 pt) y paso
        // ≤1.6× el cuerpo.
        let mut j = i;
        while j > 0 {
            let ant = &out[j - 1];
            if (ant.tamano - cuerpo).abs() > 2.0
                || (ant.x - x_cuerpo).abs() > 10.0
                || out[j].y - ant.y > 1.6 * cuerpo.max(8.0)
            {
                break;
            }
            j -= 1;
        }
        // Sin línea encima en el mismo párrafo, o la línea ya lleva
        // capitular: no es capitular.
        if j == i || out[j].capitular.is_some() {
            i += 1;
            continue;
        }
        // Profundidad de la capitular por su tamaño (2..5 renglones).
        let lineas_cap = ((letra.tamano / (cuerpo * 1.22)).round() as u32).clamp(2, 5);
        // Quita la letra de su línea y anteponla a la primera línea del
        // párrafo (la x de la línea se conserva: es la del cuerpo, para
        // que el agrupado de líneas no se rompa).
        out[i].fragmentos.remove(idx_letra);
        // (v0.31) La línea pierde la letra: su tamaño vuelve a ser el
        // del cuerpo que queda. Sin esto la línea conservaba el tamaño
        // de la letra (30 pt) y lineas_a_parrafos la partía como título
        // (tam_max >= 16 → Heading1), dejando la continuación del
        // párrafo como un Heading1 de una línea — y en LibreOffice ese
        // Heading1 siguiente hace que el párrafo de la capitular se
        // renderice grande y en negrita (medido en un docx mínimo).
        // La primera línea (j) conserva su tamaño de cuerpo: si
        // tomara el de la letra, el párrafo se partiría ahí.
        out[i].tamano = out[i]
            .fragmentos
            .iter()
            .map(|f| f.tamano)
            .fold(0.0f32, f32::max);
        // (v0.35) La línea también pierde la x de la letra: sin esto
        // conservaba la x de la capitular (210.5 pt, el borde de la
        // columna) y lineas_a_parrafos partía el párrafo en un <w:p>
        // por renglón — la continuación ("del CSIC...") empieza en
        // 230.3 pt y |210.5 - 230.3| = 19.8 > 10 pt, así que cada
        // renglón quedaba como párrafo propio y se perdía el espacio
        // de unión entre renglones ("vicepresidentedel" en el render).
        // Con la x del cuerpo que queda, los renglones se agrupan en
        // un solo párrafo y parrafo_de_lineas los une con espacio.
        out[i].x = out[i]
            .fragmentos
            .iter()
            .map(|f| f.x)
            .fold(f32::INFINITY, f32::min);
        if out[i].x == f32::INFINITY {
            out[i].x = 0.0;
        }
        // La letra y el texto que sigue forman una sola palabra
        // ("Este", "Juan", "Mercurio"): el hueco entre la capitular y
        // el texto es el hombro de la letra, no un espacio de palabra
        // (varía por letra: la E deja ~1 pt, la M ~4 pt, más que un
        // espacio real de 2.9 pt, así que el hueco no distingue). Una
        // consonante nunca es palabra sola (en español e inglés las
        // únicas palabras de una letra son a/e/i/o/u/y): si la letra
        // no puede ser palabra sola, el hueco se cierra siempre. Si
        // puede serlo ("A los..."), solo se cierra si el hueco es
        // menor que un espacio de palabra real.
        let mut letra = letra;
        if let Some(sig) = out[j]
            .fragmentos
            .iter()
            .min_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
        {
            let hueco = sig.x - (letra.x + letra.ancho);
            if hueco > 0.0 && (!puede_ser_palabra || hueco < 0.28 * cuerpo) {
                letra.ancho = sig.x - letra.x;
            }
        }
        out[j].fragmentos.insert(0, letra);
        out[j].fragmentos.sort_by(|a, b| {
            a.x.partial_cmp(&b.x)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        out[j].capitular = Some(lineas_cap);
        if out[i].fragmentos.is_empty() {
            out.remove(i);
            // No se avanza: la línea siguiente ocupa este índice.
        } else {
            i += 1;
        }
    }
    out
}

/// (v0.42, punto 11) Parte un párrafo con capitular en dos bloques:
/// la letra sola en su propio párrafo con el marco (w:framePr
/// w:dropCap) y el texto en el párrafo siguiente.
///
/// Hasta v0.41 la letra capitular (30 pt) y TODO el texto (10,5 pt)
/// iban en el mismo párrafo y el mismo marco, y en Word la capitular
/// salía deformada. La regla es general, para cualquier capitular de
/// cualquier PDF: el marco pertenece a un párrafo que solo contiene la
/// letra, y el texto fluye en el párrafo siguiente, rodeando el marco.
/// Se parte en el modelo lógico, no en el escritor: así el comparador
/// (VERA) ve los dos párrafos tanto en el modelo como releídos del
/// .docx y sus secuencias siguen cuadrando, y las secciones de dos
/// columnas no se tocan (los dos bloques quedan en la misma sección,
/// sin ningún cambio de sección entre medias).
///
/// Reparto: la letra conserva el espacio-antes, el paso de línea (la
/// altura del marco es nº de renglones × paso del cuerpo), el
/// sombreado y los sangrados; lleva después 0 y keepNext para no
/// quedarse sola al pie de página. El texto conserva el
/// espacio-después, el sombreado, los sangrados y el `fin` del
/// párrafo original. El `fin` de la letra es su primera línea
/// (y_inicio, tamaño del cuerpo), para que el post-pase de figuras
/// laterales mida su solape solo con esa línea. Guardas: solo si la
/// primera corrida es una única letra mucho mayor que el resto (misma
/// regla 1,8× del pre-pase), el resto trae texto y el párrafo no es
/// un ítem de lista (la numeración no se parte). Si no se cumple, el
/// bloque pasa tal cual. No se aplica a los rótulos de figura (su
/// y no es el inicio del párrafo).
pub(crate) fn partir_capitular(b: Bloque, y_inicio: f32) -> Vec<Bloque> {
    let es_partible = match &b {
        Bloque::Parrafo {
            corridas,
            lista,
            capitular,
            ..
        } => {
            if lista.is_some() || capitular.is_none() || corridas.len() < 2 {
                false
            } else {
                let letra = &corridas[0];
                let tam_resto = corridas[1..]
                    .iter()
                    .map(|c| c.tamano)
                    .fold(0.0f32, f32::max);
                let un_caracter = letra.texto.chars().count() == 1
                    && letra
                        .texto
                        .chars()
                        .next()
                        .map(|c| c.is_alphabetic())
                        .unwrap_or(false);
                let resto_con_texto = corridas[1..]
                    .iter()
                    .any(|c| !c.texto.trim().is_empty());
                un_caracter && resto_con_texto && tam_resto > 0.0 && letra.tamano >= 1.8 * tam_resto
            }
        }
        _ => false,
    };
    if !es_partible {
        return vec![b];
    }
    let Bloque::Parrafo {
        corridas,
        estilo,
        lista,
        espacio_antes_pt,
        espacio_despues_pt,
        centrado,
        justificado,
        colgante_pt,
        sangria_derecha_pt,
        alineacion_derecha,
        sombreado,
        capitular,
        sangria_izquierda_pt,
        keep_next,
        titulo_por_rol,
        fin,
        paso_linea_pt,
        borde_inferior,
        linea_exacta_panel,
    } = b
    else {
        unreachable!("partir_capitular: es_partible solo es true para Bloque::Parrafo");
    };
    let tam_cuerpo = corridas[1..]
        .iter()
        .map(|c| c.tamano)
        .fold(0.0f32, f32::max);
    let mut resto = corridas;
    let letra = resto.remove(0);
    vec![
        Bloque::Parrafo {
            corridas: vec![letra],
            estilo,
            lista: None,
            espacio_antes_pt,
            // Sin hueco entre la letra y el texto que la rodea.
            espacio_despues_pt: 0.0,
            centrado,
            justificado: false,
            colgante_pt: 0.0,
            sangria_derecha_pt,
            alineacion_derecha,
            sombreado: sombreado.clone(),
            capitular,
            sangria_izquierda_pt,
            // La letra no se queda sola al pie de página.
            keep_next: true,
            titulo_por_rol,
            // Solo su primera línea: el marco ocupa esa zona.
            fin: (y_inicio, tam_cuerpo),
            paso_linea_pt,
            borde_inferior: None,
            linea_exacta_panel,
        },
        Bloque::Parrafo {
            corridas: resto,
            estilo,
            lista,
            espacio_antes_pt: 0.0,
            espacio_despues_pt,
            centrado,
            justificado,
            colgante_pt,
            sangria_derecha_pt,
            alineacion_derecha,
            sombreado,
            capitular: None,
            sangria_izquierda_pt,
            keep_next,
            titulo_por_rol,
            fin,
            paso_linea_pt,
            borde_inferior,
            linea_exacta_panel,
        },
    ]
}

/// (v0.37) ¿Es esta línea un rótulo dentro de una figura? Una línea
/// cuyo rectángulo cae por completo dentro del rectángulo de una
/// imagen de la página es texto de la figura (sus rótulos), no del
/// flujo: si se deja en el flujo, parte el pie de la figura (las
/// etiquetas "Rayos X / Óptico / Radio / Infrarrojo" de la Fig 1.2
/// salían como párrafos sueltos en medio del pie). Devuelve el
/// índice del rectángulo de imagen que la contiene, o None.
/// Guardas: no es un pie ("Figura ", "Tabla ", "Gráfico "), no es
/// texto grande (un título sobre foto no se toca) y no está vacía.
/// Los fondos de página ya no están en `bordes_imagen`.
pub(crate) fn rotulo_dentro_de_imagen(
    linea: &Linea,
    bordes_imagen: &[(f32, f32, f32, f32)],
    config: &Config,
) -> Option<usize> {
    if linea.fragmentos.is_empty() || linea.tamano > 12.0 {
        return None;
    }
    let texto = texto_linea(linea, config);
    let t = texto.trim();
    if t.is_empty() {
        return None;
    }
    let minus = t.to_lowercase();
    for pref in ["figura ", "tabla ", "gráfico ", "grafico ", "figure ", "table "] {
        if minus.starts_with(pref) {
            return None;
        }
    }
    let x0 = linea.x;
    let x1 = linea
        .fragmentos
        .iter()
        .map(|f| f.x + f.ancho)
        .fold(0.0f32, f32::max);
    let y0 = linea.y - linea.tamano;
    let y1 = linea.y;
    for (i, (ix0, ix1, iy0, iy1)) in bordes_imagen.iter().enumerate() {
        if x0 >= ix0 - 1.0 && x1 <= ix1 + 1.0 && y0 >= iy0 - 1.0 && y1 <= iy1 + 1.0 {
            return Some(i);
        }
    }
    None
}

/// Paso de línea medido de un párrafo recién construido (v0.55): el
/// que `despues_de` resta del hueco (el mismo que el escritor emite
/// como su interlineado). 0.0 si no es párrafo o no tiene paso medido
/// (una sola línea: entonces `despues_de` usa el factor del documento).
fn paso_de_parrafo(b: &Bloque) -> f32 {
    match b {
        Bloque::Parrafo {
            paso_linea_pt, ..
        } => *paso_linea_pt,
        _ => 0.0,
    }
}

/// Traza de diagnóstico (NWISH_DEBUG_DESPURS=1): qué sitio escribe el
/// espacio-después de un párrafo y con qué hueco. El hueco que atraviesa
/// una imagen es el error del hueco del diagrama (v0.58): el después se
/// mide hasta la línea de texto siguiente y la imagen queda dentro.
fn traza_despues(
    sitio: &str,
    hueco: f32,
    tam_prev: f32,
    tam_sig: f32,
    paso_prev: f32,
    resultado: f32,
    tope_imagen: bool,
) {
    if std::env::var_os("NWISH_DEBUG_DESPURS").is_some() {
        eprintln!(
            "DESPUES {} hueco={:.1} tam_prev={:.1} tam_sig={:.1} paso={:.1} -> {:.1}{}",
            sitio,
            hueco,
            tam_prev,
            tam_sig,
            paso_prev,
            resultado,
            if tope_imagen { " [imagen]" } else { "" }
        );
    }
}

/// Rango horizontal de un párrafo (x de su primera línea a x1 de su
/// último fragmento), para decidir si una imagen está entre medias.
fn rango_x_parrafo(lineas: &[Linea]) -> (f32, f32) {
    let mut x0 = f32::INFINITY;
    let mut x1 = 0.0f32;
    for l in lineas {
        x0 = x0.min(l.x);
        for f in &l.fragmentos {
            x1 = x1.max(f.x + f.ancho);
        }
    }
    if x0.is_infinite() {
        x0 = 0.0;
    }
    (x0, x1)
}

/// Hueco hasta la línea siguiente, topado por la imagen que caiga en
/// medio (v0.58). REGLA GENERAL: «Cuando una imagen cae entre dos
/// líneas de texto, el hueco para el espacio-después del párrafo que se
/// cierra se mide hasta la parte superior de la imagen, no hasta la base
/// de la línea siguiente.» Sin la corrección, la altura de la imagen
/// quedaba dentro del hueco y el después salía inflado (topado a 30 pt):
/// el hueco del diagrama del demo (39 pt frente a 8 pt reales). Solo
/// vale si la imagen solapa en horizontal con el párrafo (una imagen de
/// otra columna no está entre medias) y empieza entre la última base del
/// párrafo y la base siguiente. Devuelve el hueco topado o None.
fn hueco_hasta_imagen(
    bordes_imagen: &[(f32, f32, f32, f32)],
    y_prev: f32,
    y_sig: f32,
    x0_parrafo: f32,
    x1_parrafo: f32,
) -> Option<f32> {
    let mut tope: Option<f32> = None;
    for (x0, x1, y0, _y1) in bordes_imagen {
        if *y0 > y_prev && *y0 < y_sig && *x0 < x1_parrafo && *x1 > x0_parrafo {
            tope = Some(match tope {
                None => *y0,
                Some(t) => t.min(*y0),
            });
        }
    }
    tope.map(|y0| y0 - y_prev)
}

pub(crate) fn lineas_a_parrafos(
    lineas: &[Linea],
    estado: &mut EstadoListas,
    muestras_paso: &mut Vec<(f32, f32)>,
    muestras_despues: &mut Vec<(f32, f32)>,
    muestras_despues_lista: &mut Vec<(f32, f32)>,
    primera_info: &mut Option<(f32, f32)>,
    // Base de la línea que sigue a este lote (para medir el después del
    // último párrafo): (y, tamaño, es_tabla). None si no hay siguiente.
    y_siguiente: Option<(f32, f32, bool)>,
    // Centro horizontal de la página (ancho/2) para detectar párrafos
    // centrados; <= 0 desactiva la detección (texto girado).
    centro_pagina: f32,
    // Paso de renglón medido del documento (múltiplo del tamaño) para
    // el cálculo del después. 1.2 si no se midió.
    factor_paso: f32,
    // Espacio antes del primer párrafo del lote (medido por quien llama
    // cuando el lote sigue a una tabla). 0.0 = ninguno.
    antes_primero: f32,
    // Degradados de la página: un párrafo con degradado de fondo lleva
    // su color dominante como sombreado.
    degradados: &[crate::pdf_entrada::Degradado],
    // Rectángulos sólidos de la página (v0.21): ver
    // parrafo_de_lineas.
    rellenos: &[crate::pdf_entrada::Relleno],
    // Rectángulos de las imágenes de la página (v0.18): (x0, x1, y0,
    // y1) para la alineación derecha de párrafos. &[] = no hay
    // imágenes (texto girado, cajas de texto).
    bordes_imagen: &[(f32, f32, f32, f32)],
    // Márgenes del documento (arriba, derecha, abajo, izquierda)
    // para calcular la sangría derecha.
    margenes: (f32, f32, f32, f32),
    config: &Config,
    // Tamaño del cuerpo de la página (v0.39, ver
    // tamano_cuerpo_pagina): el umbral de título es relativo a él.
    // 0.0 = no medido (umbrales absolutos de antes).
    tam_cuerpo_pagina: f32,
) -> Vec<(Bloque, f32)> {
    // (v0.31) Capitulares: una letra grande al inicio de un renglón
    // que es la capitular del párrafo se fusiona con su primera línea
    // antes de agrupar (ver fusionar_capitulares).
    let lineas_mod = fusionar_capitulares(lineas, config);
    // (v0.37, Planetas) Títulos con dos tamaños en la misma base se
    // parten por el cambio de tamaño antes de agrupar (ver
    // partir_lineas_tamano_mixto en lineas.rs): si no, la línea del
    // planeta se pegaba al título del documento.
    let lineas_mod = partir_lineas_tamano_mixto(&lineas_mod, config);
    // (v0.43, punto 12) Listas a varias columnas en la misma base:
    // una fila con dos viñetas es dos ítems, no uno (ver
    // partir_lineas_lista_multisegmento en reconstruccion_listas.rs).
    let lineas_mod = partir_lineas_lista_multisegmento(&lineas_mod, config);
    // (v0.43, punto 6) Líneas-fragmento (símbolos sueltos, variables
    // matemáticas, piezas de fórmula) en su propia línea: se funden
    // con la línea vecina antes de agrupar, para que no formen un
    // párrafo propio que subiría a título (ver
    // fusionar_lineas_fragmento).
    let lineas_mod = fusionar_lineas_fragmento(lineas_mod, config);
    let lineas: &[Linea] = &lineas_mod;
    let mut bloques: Vec<(Bloque, f32)> = Vec::new();
    let mut actual: Vec<Linea> = Vec::new();
    // (v0.37) Rótulos dentro de una figura (ver
    // rotulo_dentro_de_imagen): (índice de la imagen, línea).
    let mut rotulos: Vec<(usize, Linea)> = Vec::new();
    let mut actual_lista: Option<Lista> = None;
    let mut actual_x_texto: f32 = 0.0;
    let mut y_inicio: f32 = 0.0;
    // (v0.45, WC) Herencia de alineación derecha (ver
    // `continua_derecha`): el último párrafo cerrado de una línea
    // alineado a la derecha, y la x1 de la línea actual si debe
    // heredarla. Solo vale para el párrafo que sigue inmediatamente.
    let mut ultimo_derecha: Option<InfoDerecha> = None;
    let mut heredar_derecha: Option<f32> = None;
    // Borde derecho del área de texto, para la sangría exacta de la
    // herencia (área derecha − x1).
    let area_der = centro_pagina * 2.0 - margenes.1;
    // Un párrafo es "normal" si su tamaño mayor es de cuerpo (< 13 pt);
    // los títulos (13 pt o más) llevan su propio espaciado y no entran
    // en las muestras del cuerpo.
    let es_normal =
        |ls: &[Linea]| ls.iter().map(|l| l.tamano).fold(0.0f32, f32::max) < 13.0;
    // (v0.84, R119) Borde izquierdo del cuerpo: el margen del
    // documento. La x modal del lote fallaba cuando el lote era
    // casi todo lista (el modal era el marcador, no el cuerpo, y
    // la sangría salía corta). En columna derecha la sangría
    // medida supera la guarda y manda la numeración.
    let borde_cuerpo = margenes.3;
    for linea in lineas {
        // (v0.37) Rótulo dentro de una figura: no entra al flujo
        // (partiría el pie); se recoge para emitirlo pegado a su
        // figura, bajo ella, al final de este lote.
        if let Some(idx_img) = rotulo_dentro_de_imagen(linea, bordes_imagen, config) {
            rotulos.push((idx_img, linea.clone()));
            continue;
        }
        // (v0.61, R17) Un encabezado numerado no es un ítem de lista:
        // su número queda como texto literal y el renglón sigue el
        // camino normal de párrafo (ver es_titulo_suelto, que lo
        // separa del cuerpo que le sigue).
        if let Some(marcador) = marcador_de_linea(linea, config).filter(|m| {
            es_item_valido(m, linea, estado)
                && !es_encabezado_numerado(linea, m, tam_cuerpo_pagina, config)
        }) {
            // Cierra el párrafo anterior y abre un ítem de lista.
            if !actual.is_empty() {
                // Ítem de lista -> ítem de lista: el hueco entre ambos
                // menos el paso es el después de los ítems.
                if actual_lista.is_some() && es_normal(&actual) {
                    let prev = actual.last().unwrap();
                    muestras_despues_lista.push((linea.y - prev.y, prev.tamano));
                }
                let mut b = parrafo_de_lineas(&actual, actual_lista, centro_pagina, degradados, rellenos, bordes_imagen, margenes, config, tam_cuerpo_pagina);
                let paso_prev = paso_de_parrafo(&b);
                if let Bloque::Parrafo {
                    espacio_despues_pt, ..
                } = &mut b
                {
                    let prev = actual.last().unwrap();
                    let (x0p, x1p) = rango_x_parrafo(&actual);
                    let (hueco_ef, tam_sig_ef, tope) = match hueco_hasta_imagen(
                        bordes_imagen,
                        prev.y,
                        linea.y,
                        x0p,
                        x1p,
                    ) {
                        Some(h) => (h, prev.tamano, true),
                        None => (linea.y - prev.y, linea.tamano, false),
                    };
                    let d = despues_de(hueco_ef, prev.tamano, tam_sig_ef, paso_prev, factor_paso, false);
                    traza_despues("lista", hueco_ef, prev.tamano, tam_sig_ef, paso_prev, d, tope);
                    *espacio_despues_pt = d;
                }
                // (v0.45, WC) Herencia de alineación derecha (ver
                // `continua_derecha`): si este párrafo es la
                // continuación de un rótulo alineado a la derecha,
                // hereda su alineación con la sangría exacta.
                if let Some(x1) = heredar_derecha.take() {
                    if let Bloque::Parrafo {
                        centrado,
                        alineacion_derecha,
                        sangria_derecha_pt,
                        ..
                    } = &mut b
                    {
                        if !*centrado {
                            *alineacion_derecha = true;
                            *sangria_derecha_pt = Some((area_der - x1).max(0.0));
                        }
                    }
                }
                // El párrafo que se cierra, si es de una línea y
                // alineado a la derecha, es el que puede heredar el
                // siguiente. Si no lo es, el registro se conserva:
                // un título centrado entre los dos renglones de una
                // etiqueta («PADRÓN OFICIAL» entre «PADRÓN
                // ACTUALIZADO» y «AL 31/05/23») no cancela la
                // herencia; el hueco ≤1.6× tamaño la acota.
                if actual.len() == 1 {
                    if let Bloque::Parrafo {
                        alineacion_derecha: true,
                        ..
                    } = &b
                    {
                        ultimo_derecha = Some(info_derecha(&actual[0]));
                    }
                }
                // (v0.42, punto 11) Una capitular se emite en dos
                // párrafos: la letra sola con su marco y el texto
                // aparte (ver partir_capitular).
                for pb in partir_capitular(b, y_inicio) {
                    bloques.push((pb, y_inicio));
                }
                actual.clear();
            }
            // (v0.60, R13) Continuidad POR NIVEL y nivel por la
            // etiqueta: un ítem numerado continúa el grupo si su
            // prefijo coincide con el del ítem anterior y su último
            // componente es el anterior+1; un nivel más hondo
            // continúa si el padre es el ítem anterior y empieza en
            // 1. El nivel es nº componentes − 1: la sangría sola
            // nunca crea un sub-nivel (el caso evolución, lista
            // indentada 1.–6. de un solo nivel, sigue en ilvl 0).
            // Las viñetas: nivel por sangría y numId por grupo
            // (v0.94, R149, marcador medido).
            let (nivel, num_id, inicios) = if marcador.numerada {
                let c: &[u32] = &marcador.componentes;
                let prev: &[u32] = &estado.ultimo_comp;
                let continua = estado.ultimo_tipo == Some(TipoLista::Numerada)
                    && !prev.is_empty()
                    && if c.len() <= prev.len() {
                        c[..c.len() - 1] == prev[..c.len() - 1]
                            && c[c.len() - 1] == prev[c.len() - 1] + 1
                    } else {
                        c.len() == prev.len() + 1
                            && c[..c.len() - 1] == prev[..]
                            && c[c.len() - 1] == 1
                    };
                let num_id = if continua {
                    estado.siguiente_num_id - 1
                } else {
                    let id = estado.siguiente_num_id;
                    estado.siguiente_num_id += 1;
                    id
                };
                if !continua {
                    estado.primeros = [None; 3];
                    estado.x_base = linea.x;
                }
                let mut inicios = [None; 3];
                for (n, v) in c.iter().enumerate() {
                    if estado.primeros[n].is_none() {
                        estado.primeros[n] = Some(*v);
                        inicios[n] = Some(*v);
                    }
                    estado.ultimos_nivel[n] = Some(*v);
                }
                for n in c.len()..3 {
                    estado.ultimos_nivel[n] = None;
                }
                estado.ultimo_comp = c.to_vec();
                estado.ultimo_tipo = Some(TipoLista::Numerada);
                ((c.len() - 1) as u32, num_id, inicios)
            } else {
                let continua = estado.ultimo_tipo == Some(TipoLista::Vineta);
                if !continua {
                    estado.x_base = linea.x;
                }
                estado.ultimo_tipo = Some(TipoLista::Vineta);
                // (v0.94, R149) Cada grupo de viñetas lleva su
                // numId (antes todas compartían el 1): qué pasa —
                // el marcador medido («-», «▪») salía siempre
                // •/o/▪ por nivel; por qué — un solo abstractNum
                // para todas las listas no puede guardar el
                // marcador de cada una. Grupo nuevo, numId nuevo,
                // como las numeradas; la continuidad es la misma
                // de siempre (último tipo viñeta).
                let nivel = (((linea.x - estado.x_base) / 36.0).round() as i32)
                    .clamp(0, 8) as u32;
                // Cambio de marcador en el mismo nivel = otra
                // lista (guion y luego cuadrado pegados no son
                // un solo grupo con el primer marcador).
                let cambio_marca = continua
                    && estado.vinetas_nivel[nivel as usize].is_some()
                    && estado.vinetas_nivel[nivel as usize] != marcador.vineta;
                let num_id = if continua
                    && !cambio_marca
                    && estado.ultimo_num_id_vineta != 0
                {
                    estado.ultimo_num_id_vineta
                } else {
                    let id = estado.siguiente_num_id;
                    estado.siguiente_num_id += 1;
                    estado.ultimo_num_id_vineta = id;
                    estado.vinetas_nivel = [None; 9];
                    if cambio_marca {
                        estado.x_base = linea.x;
                    }
                    id
                };
                estado.vinetas_nivel[nivel as usize] = marcador.vineta;
                (nivel, num_id, [None; 3])
            };
            let limpia = quitar_marcador(linea, marcador.ancho);
            actual_x_texto = limpia.x;
            y_inicio = linea.y;
            // (v0.84, R119) Sangría de lista medida: qué pasa — la
            // numeración fija (36/18 pt) sangraba el ítem 18 pt de
            // más cuando el PDF pone el marcador en el borde del
            // cuerpo y el texto a 18 pt; cada ítem partía en más
            // renglones. Se mide texto y marcador contra el borde
            // del cuerpo del lote; fuera de rango, no se mide.
            let sangria_texto = limpia.x - borde_cuerpo;
            let colgante_lista = limpia.x - linea.x;
            let (sangria_texto_pt, colgante_pt) = if (0.0..=90.0).contains(&sangria_texto)
                && (6.0..=40.0).contains(&colgante_lista)
                && linea.x >= borde_cuerpo - 3.0
            {
                (sangria_texto, colgante_lista)
            } else {
                (-1.0, -1.0)
            };
            actual_lista = Some(Lista {
                num_id,
                nivel,
                inicios,
                sangria_texto_pt,
                colgante_pt,
                vineta: marcador.vineta,
            });
            actual.push(limpia);
            continue;
        }
        if !actual.is_empty() {
            // (v0.48, W5) Cierre de dos firmas en el flujo de
            // párrafos: dos renglones seguidos, cada uno con dos
            // segmentos centrados en su mitad, son un bloque de dos
            // columnas sin bordes, no dos párrafos centrados con las
            // firmas pegadas. Decide el camino compacto de
            // bloque_dos_columnas (ver lados_centrados); en esta vía
            // no hay reglas horizontales a mano, así que la guarda de
            // separador de filas no aplica aquí. Solo vale si el
            // párrafo abierto es de una sola línea y no es lista: el
            // bloque consume la línea entrante.
            if actual_lista.is_none() && actual.len() == 1 {
                if let Some(tabla) = bloque_dos_columnas(
                    &[actual[0].clone(), linea.clone()],
                    centro_pagina * 2.0,
                    config,
                    &[],
                ) {
                    bloques.push((tabla, y_inicio));
                    actual.clear();
                    continue;
                }
            }
            let prev = actual.last().unwrap();
            let hueco = linea.y - prev.y;
            let mismo_tamano = (linea.tamano - prev.tamano).abs() <= 2.0;
            let cerca = hueco <= 1.6 * prev.tamano.max(8.0);
            // (v0.60, R10) Título suelto: no se fusiona con el
            // cuerpo que le sigue (ver es_titulo_suelto): si es
            // verdad, ninguna de las tres fusiones dispara y el
            // párrafo se cierra en el camino de abajo.
            let titulo_suelto =
                es_titulo_suelto(&actual, linea, tam_cuerpo_pagina, config);
            // (v0.61, R18) Referencias: una entrada que empezó por
            // «[n]» solo continúa con renglones sangrados que no
            // empiezan por «[n]» (la sangría francesa del PDF); una
            // entrada nueva («[n]») nunca se fusiona con la anterior
            // (la fusión normal las pegaría: misma x y tamaño).
            let ref_actual =
                !actual.is_empty() && es_inicio_referencia(&actual[0], config);
            let ref_linea = es_inicio_referencia(linea, config);
            if ref_actual
                && !ref_linea
                && mismo_tamano
                && cerca
                && linea.x > actual[0].x
                && linea.x - actual[0].x <= 40.0
            {
                if es_normal(&actual) {
                    let razon = hueco / prev.tamano.max(6.0);
                    if (1.0..=2.5).contains(&razon) {
                        muestras_paso.push((hueco, prev.tamano));
                    }
                }
                actual.push(linea.clone());
                continue;
            }
            if !titulo_suelto && actual_lista.is_some() {
                // Continuación de un ítem: mismo x de texto y cerca.
                if mismo_tamano && cerca && (linea.x - actual_x_texto).abs() <= 10.0 {
                    if es_normal(&actual) {
                        let razon = hueco / prev.tamano.max(6.0);
                        if (1.0..=2.5).contains(&razon) {
                            muestras_paso.push((hueco, prev.tamano));
                        }
                    }
                    actual.push(linea.clone());
                    continue;
                }
            } else if !titulo_suelto
                && !ref_actual
                && !ref_linea
                && mismo_tamano
                && cerca
                && (linea.x - actual[0].x).abs() <= 10.0
            {
                // Muestra de paso: el hueco entre dos baselines seguidas
                // del mismo párrafo es su interlineado real en el PDF.
                if es_normal(&actual) {
                    let razon = hueco / prev.tamano.max(6.0);
                    if (1.0..=2.5).contains(&razon) {
                        muestras_paso.push((hueco, prev.tamano));
                    }
                }
                actual.push(linea.clone());
                continue;
            } else if !titulo_suelto
                && es_continuacion_titulo(&actual, linea, tam_cuerpo_pagina, config)
            {
                // (v0.43, punto 6) Continuación de un título envuelto:
                // la línea no se une por x (título centrado: cada
                // renglón empieza en otra x), pero es el mismo título
                // en el renglón siguiente (ver es_continuacion_titulo).
                actual.push(linea.clone());
                continue;
            }
            // Cierra el párrafo: muestra de espacio-después si el que
            // cierra y el que empieza son párrafos normales sin lista y
            // sin título (el hueco menos el paso es el después).
            if es_normal(&actual) && actual_lista.is_none() && linea.tamano < 13.0 {
                muestras_despues.push((hueco, prev.tamano));
            }
            let mut b = parrafo_de_lineas(&actual, actual_lista, centro_pagina, degradados, rellenos, bordes_imagen, margenes, config, tam_cuerpo_pagina);
            let paso_prev = paso_de_parrafo(&b);
            if let Bloque::Parrafo {
                espacio_despues_pt, ..
            } = &mut b
            {
                let (x0p, x1p) = rango_x_parrafo(&actual);
                let (hueco_ef, tam_sig_ef, tope) = match hueco_hasta_imagen(
                    bordes_imagen,
                    prev.y,
                    linea.y,
                    x0p,
                    x1p,
                ) {
                    Some(h) => (h, prev.tamano, true),
                    None => (hueco, linea.tamano, false),
                };
                let d = despues_de(hueco_ef, prev.tamano, tam_sig_ef, paso_prev, factor_paso, false);
                traza_despues("cierre", hueco_ef, prev.tamano, tam_sig_ef, paso_prev, d, tope);
                *espacio_despues_pt = d;
            }
            // (v0.45, WC) Herencia de alineación derecha (ver
            // `continua_derecha`).
            if let Some(x1) = heredar_derecha.take() {
                if let Bloque::Parrafo {
                    centrado,
                    alineacion_derecha,
                    sangria_derecha_pt,
                    ..
                } = &mut b
                {
                    if !*centrado {
                        *alineacion_derecha = true;
                        *sangria_derecha_pt = Some((area_der - x1).max(0.0));
                    }
                }
            }
            // El párrafo que se cierra, si es de una línea y
            // alineado a la derecha, es el que puede heredar el
            // siguiente; si no, el registro se conserva (ver el
            // cierre de la rama de marcador, arriba).
            if actual.len() == 1 {
                if let Bloque::Parrafo {
                    alineacion_derecha: true,
                    ..
                } = &b
                {
                    ultimo_derecha = Some(info_derecha(&actual[0]));
                }
            }
            // (v0.42, punto 11) Una capitular se emite en dos
            // párrafos: la letra sola con su marco y el texto aparte
            // (ver partir_capitular).
            for pb in partir_capitular(b, y_inicio) {
                bloques.push((pb, y_inicio));
            }
            actual.clear();
            actual_lista = None;
        }
        // (v0.45, WC) ¿Esta línea continúa un rótulo alineado a la
        // derecha? El registro no se consume si no continúa: un
        // párrafo entre los dos renglones de la etiqueta no cancela
        // la herencia. Caduca por hueco (más de 1.6× el tamaño por
        // debajo del rótulo) y se consume al heredar.
        if let Some(info) = ultimo_derecha {
            if linea.y - info.2 > 1.6 * info.0.max(8.0) {
                ultimo_derecha = None;
            } else if let Some(x1) = continua_derecha(info, linea) {
                heredar_derecha = Some(x1);
                ultimo_derecha = None;
            }
        }
        y_inicio = linea.y;
        actual_x_texto = linea.x;
        actual.push(linea.clone());
    }
    if !actual.is_empty() {
        let mut b = parrafo_de_lineas(&actual, actual_lista, centro_pagina, degradados, rellenos, bordes_imagen, margenes, config, tam_cuerpo_pagina);
        let paso_prev = paso_de_parrafo(&b);
        if let Some((y_sig, tam_sig, es_tabla_sig)) = y_siguiente {
            if let Bloque::Parrafo {
                espacio_despues_pt, ..
            } = &mut b
            {
                let prev = actual.last().unwrap();
                // (v0.58) Con tabla siguiente no se topa: el hueco es
                // hasta la primera fila y lleva su propio ajuste (−1).
                // (v0.59, R6b) Pero si entre el párrafo y la primera
                // fila hay una imagen, y su parte superior queda a
                // más de dos pasos por encima de la primera fila (es
                // la parte superior visual de la tabla, no una imagen
                // de celda), el hueco se mide hasta esa imagen.
                let (hueco_ef, tam_sig_ef, tope) = if es_tabla_sig {
                    let (x0p, x1p) = rango_x_parrafo(&actual);
                    match hueco_hasta_imagen(bordes_imagen, prev.y, y_sig, x0p, x1p) {
                        Some(h) if y_sig - (prev.y + h) > 2.0 * paso_prev => {
                            (h, prev.tamano, true)
                        }
                        _ => (y_sig - prev.y, tam_sig, false),
                    }
                } else {
                    let (x0p, x1p) = rango_x_parrafo(&actual);
                    match hueco_hasta_imagen(bordes_imagen, prev.y, y_sig, x0p, x1p) {
                        Some(h) => (h, prev.tamano, true),
                        None => (y_sig - prev.y, tam_sig, false),
                    }
                };
                let d = despues_de(
                    hueco_ef,
                    prev.tamano,
                    tam_sig_ef,
                    paso_prev,
                    factor_paso,
                    es_tabla_sig,
                );
                traza_despues("lote", hueco_ef, prev.tamano, tam_sig_ef, paso_prev, d, tope);
                *espacio_despues_pt = d;
            }
        }
        // (v0.45, WC) Herencia de alineación derecha (ver
        // `continua_derecha`): el último párrafo del lote también
        // puede ser la continuación de un rótulo.
        if let Some(x1) = heredar_derecha.take() {
            if let Bloque::Parrafo {
                centrado,
                alineacion_derecha,
                sangria_derecha_pt,
                ..
            } = &mut b
            {
                if !*centrado {
                    *alineacion_derecha = true;
                    *sangria_derecha_pt = Some((area_der - x1).max(0.0));
                }
            }
        }
        // (v0.42, punto 11) Una capitular se emite en dos párrafos:
        // la letra sola con su marco y el texto aparte (ver
        // partir_capitular).
        for pb in partir_capitular(b, y_inicio) {
            bloques.push((pb, y_inicio));
        }
    }
    // El antes del primer párrafo del lote (cuando sigue a una tabla).
    if antes_primero > 0.0 {
        if let Some((Bloque::Parrafo { espacio_antes_pt, .. }, _)) = bloques.first_mut() {
            *espacio_antes_pt = antes_primero;
        }
    }
    // Primera información del documento: la base y el tamaño del primer
    // párrafo emitido (sirve para medir el "antes" del título inicial).
    if primera_info.is_none() {
        if let Some((Bloque::Parrafo { corridas, .. }, y)) = bloques.first() {
            let tam_max = corridas
                .iter()
                .map(|c| c.tamano)
                .fold(0.0f32, f32::max);
            *primera_info = Some((*y, tam_max));
        }
    }
    // (v0.43, punto 7) Rótulos de figura: un cuadro de texto por
    // imagen, anclado sobre la foto en su posición medida. Antes
    // salían como un párrafo en flujo bajo la figura (con keepNext
    // para no partirse del pie): el rótulo impreso SOBRE la foto
    // — ejes, cifras, créditos — quedaba como texto suelto bajo
    // ella, lejos de su sitio. El cuadro lleva las líneas del
    // rótulo como un párrafo, sin borde ni relleno (el texto va
    // directo sobre la foto, que es su fondo: `sobre_foto` evita
    // que el post-pase oscurezca un rótulo claro). Se ordena por
    // la y medida de su primera línea.
    if !rotulos.is_empty() {
        rotulos.sort_by_key(|(idx, _)| *idx);
        let mut i = 0;
        while i < rotulos.len() {
            let idx_img = rotulos[i].0;
            let mut grupo: Vec<Linea> = Vec::new();
            while i < rotulos.len() && rotulos[i].0 == idx_img {
                grupo.push(rotulos[i].1.clone());
                i += 1;
            }
            // Caja medida del rótulo (misma fórmula que el sombreado
            // de párrafo: primera base menos el ascendente, última
            // base más el descendente).
            let x0 = grupo
                .iter()
                .flat_map(|l| l.fragmentos.iter().map(|f| f.x))
                .fold(f32::INFINITY, f32::min);
            let x1 = grupo
                .iter()
                .flat_map(|l| l.fragmentos.iter().map(|f| f.x + f.ancho))
                .fold(0.0f32, f32::max);
            let y0 = grupo.first().map(|l| l.y - l.tamano).unwrap_or(0.0);
            let y1 = grupo
                .last()
                .map(|l| l.y + l.tamano * 0.3)
                .unwrap_or(0.0);
            if !(x0.is_finite() && x1 > x0 && y1 > y0) {
                continue;
            }
            let b = parrafo_de_lineas(
                &grupo, None, centro_pagina, degradados, rellenos, bordes_imagen,
                margenes, config, tam_cuerpo_pagina,
            );
            if let Bloque::Parrafo {
                corridas,
                estilo,
                lista,
                centrado,
                ..
            } = b
            {
                if corridas.iter().any(|c| !c.texto.trim().is_empty()) {
                    bloques.push((
                        Bloque::CuadroTexto {
                            x_pt: x0,
                            y_pt: y0,
                            ancho_pt: x1 - x0,
                            alto_pt: y1 - y0,
                            parrafos: vec![ParrafoTexto {
                                corridas,
                                estilo,
                                lista,
                                centrado,
                            }],
                            borde: None,
                            relleno: None,
                            sobre_foto: true,
                            rotacion_grados: 0.0,
                            // (v0.53) Ancla absoluta por defecto; el
                            // pase de anclaje la pasa a párrafo fuera
                            // de diapositivas.
                            ancla_parrafo: false,
                            anclado: true,
                            espacio_antes_pt: 0.0,
                            radio_pt: 0.0,
                        },
                        y0,
                    ));
                }
            }
        }
    }
    // (v0.43, punto 6) Fragmentos que llegaron a título (micro-texto
    // de tabla, piezas de fórmula, filas de tabla consecutivas): se
    // despromocionan o se funden en un párrafo Normal (ver
    // despromocionar_fragmentos). Va al final, con los bloques ya
    // definitivos (incluidos los rótulos de figura).
    despromocionar_fragmentos(&mut bloques);
    bloques
}

/// Un carácter es un símbolo suelto a efectos de fragmento (v0.43,
/// punto 4; extraído aquí para reutilizarlo en la fusión de líneas):
/// no es alfanumérico, o es un modificador de espaciado / marca
/// combinante (ˆ U+02C6 y ˜ U+02DC son Lm para Rust, pero son
/// acentos, no letras).
pub(crate) fn es_simbolo_suelto(c: char) -> bool {
    !c.is_alphanumeric()
        || matches!(c,
            '\u{02B0}'..='\u{02FF}'
            | '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE20}'..='\u{FE2F}')
}

/// Símbolo matemático o adorno que nunca forma palabra por sí solo:
/// operadores y puntuación matemática (es_simbolo_suelto), letras
/// griegas y superíndices. Una línea que solo trae estos (y letras o
/// dígitos sueltos) es una pieza de fórmula o de adorno, no un título.
fn es_simbolo_matematico(c: char) -> bool {
    es_simbolo_suelto(c)
        || matches!(c,
            '\u{0370}'..='\u{03FF}' // griego y copto
            | '\u{1F00}'..='\u{1FFF}' // griego extendido
            | '\u{2070}'..='\u{209F}' // superíndices y subíndices
            | '\u{00B2}' | '\u{00B3}' | '\u{00B9}')
}

/// ¿El texto trae una palabra (2+ letras seguidas)? Una línea sin
/// palabra no puede ser un título: los títulos están hechos de
/// palabras ('La pista', 'Results'); una fórmula ('L = 0.01L', '(D ,
/// N) + L (D , D )') o un racimo de símbolos ('ˆ t ˆ t') no trae
/// ninguna.
fn tiene_palabra(texto: &str) -> bool {
    let mut racha = 0usize;
    for c in texto.chars() {
        if c.is_alphabetic() {
            racha += 1;
            if racha >= 2 {
                return true;
            }
        } else {
            racha = 0;
        }
    }
    false
}

/// ¿La línea es un fragmento (v0.43, punto 6)? Una línea-fragmento
/// es una pieza suelta de fórmula, de adorno o de tabla que quedó en
/// su propia línea al agrupar y que, por ser corta y en negrita o de
/// tamaño de cuerpo, subiría a título. No es un encabezado real corto:
/// la distinción es el CONTENIDO, no la longitud (las dos reglas
/// descartadas con evidencia —«≤2 caracteres → Normal» mataría 42
/// encabezados reales, y «≥50% tokens numéricos» cazaría filas pero
/// también autores y etiquetas de ejes— no se usan).
///
/// Es fragmento si cumple UNA de:
/// - (a) 1–4 caracteres sin espacios, todos símbolos (ˆ ˜ ✦ ∗ ′ …).
/// - (b) un solo carácter alfanumérico que no es numeral romano ni
///   marcador de sección: variable matemática ('f'), folio ('3').
///   'I', 'V', 'X', 'L', 'C', 'D' y 'M' solos NO se tocan: pueden
///   ser el número romano de una parte o capítulo.
/// - (c) línea solo matemática, de cualquier longitud: trae un
///   símbolo matemático y ninguna palabra de 2+ letras ('ˆ t ˆ t',
///   '˜ (1)', 'L = 0.01L', '(D , N) + L (D , D ) + L (N, N )').
/// No es fragmento: una línea con una palabra de 2+ letras ('No',
/// 'Si', 'Model 1', 'mg /L' —'mg' es palabra—), una capitular ni un
/// ítem de lista.
fn linea_es_fragmento(linea: &Linea, config: &Config) -> bool {
    if linea.capitular.is_some() || marcador_de_linea(linea, config).is_some() {
        return false;
    }
    let texto: String = linea
        .fragmentos
        .iter()
        .map(|f| f.texto.as_str())
        .collect();
    let sin_espacios: Vec<char> = texto.chars().filter(|c| !c.is_whitespace()).collect();
    if sin_espacios.is_empty() {
        return false;
    }
    if sin_espacios.len() <= 4
        && sin_espacios.iter().all(|c| es_simbolo_suelto(*c))
    {
        return true;
    }
    if sin_espacios.len() == 1 {
        let c = sin_espacios[0];
        if c.is_alphanumeric()
            && !matches!(c, 'I' | 'V' | 'X' | 'L' | 'C' | 'D' | 'M')
        {
            return true;
        }
    }
    if sin_espacios.iter().any(|c| es_simbolo_matematico(*c)) && !tiene_palabra(&texto) {
        return true;
    }
    false
}

/// Rango en x de una línea (del primer al último fragmento).
fn rango_x_linea(linea: &Linea) -> (f32, f32) {
    let x0 = linea
        .fragmentos
        .iter()
        .map(|f| f.x)
        .fold(f32::INFINITY, f32::min);
    let x1 = linea
        .fragmentos
        .iter()
        .map(|f| f.x + f.ancho)
        .fold(0.0f32, f32::max);
    (
        if x0.is_finite() { x0 } else { linea.x },
        if x1 > 0.0 { x1 } else { linea.x },
    )
}

/// Operador matemático de verdad (no simple puntuación): igualdad,
/// operadores, griego y super/subíndices. Sirve para distinguir una
/// línea de fórmula («da = S = S · α (1)») de una línea de cuerpo
/// con puntuación («There are no fields on this page.»): el punto,
/// la coma o el paréntesis NO cuentan.
fn es_operador_matematico(c: char) -> bool {
    matches!(c,
        '=' | '+' | '\u{2212}' | '\u{00D7}' | '\u{00F7}' | '\u{00B7}'
        | '\u{00B1}' | '\u{2264}' | '\u{2265}' | '\u{2260}' | '\u{2248}'
        | '\u{2211}' | '\u{220F}' | '\u{222B}' | '\u{221A}' | '\u{221E}'
        | '\u{2190}'..='\u{21FF}' // flechas
        | '\u{0370}'..='\u{03FF}' // griego y copto
        | '\u{1F00}'..='\u{1FFF}' // griego extendido
        | '\u{2070}'..='\u{209F}' // superíndices y subíndices
        | '\u{00B2}' | '\u{00B3}' | '\u{00B9}'
        | '\u{02C6}' | '\u{02DC}' // ˆ ˜
        | '\u{2032}' | '\u{2033}') // ′ ″
}

/// ¿La línea es de fórmula? Trae al menos un operador matemático
/// (ver es_operador_matematico). Una línea de cuerpo con puntuación
/// corriente no lo es.
fn linea_es_formula(linea: &Linea) -> bool {
    linea
        .fragmentos
        .iter()
        .any(|f| f.texto.chars().any(es_operador_matematico))
}

/// ¿El fragmento es una sola letra suelta (tipo (b) de
/// linea_es_fragmento)? Una variable ('f', 'w') o un folio ('3'):
/// un solo carácter alfanumérico que no es numeral romano ni
/// marcador. Los símbolos (ˆ ˜ ✦) y las piezas matemáticas
/// ('ˆ t ˆ t') NO son letra suelta: ojo, 'ˆ' (U+02C6) es categoría
/// Lm en Unicode y Rust lo cuenta como alfanumérico, así que se
/// excluye explícitamente con es_simbolo_suelto.
fn fragmento_es_letra_suelta(linea: &Linea, config: &Config) -> bool {
    if linea.capitular.is_some() || marcador_de_linea(linea, config).is_some() {
        return false;
    }
    let sin_espacios: Vec<char> = linea
        .fragmentos
        .iter()
        .flat_map(|f| f.texto.chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    sin_espacios.len() == 1
        && sin_espacios[0].is_alphanumeric()
        && !es_simbolo_suelto(sin_espacios[0])
        && !matches!(sin_espacios[0], 'I' | 'V' | 'X' | 'L' | 'C' | 'D' | 'M')
}

/// Fusionar líneas-fragmento con la línea vecina (v0.43, punto 6):
/// una línea-fragmento (ver linea_es_fragmento) se une a la línea
/// más cercana en vertical, anterior o siguiente, cuando es parte de
/// la misma línea o celda lógica: hueco de renglón (≤ 1,6 × el tamaño
/// mayor) y solape en x (misma columna: en dos columnas la línea
/// anterior en y puede ser de la otra columna y no se toca). Los
/// fragmentos de la línea se añaden a los de la vecina, ordenados por
/// x; el hueco entre ellos lo resuelve parrafo_de_lineas como espacio
/// de palabra si mide como tal ('f' + 'ˆ' se pegan como fˆ, un
/// símbolo con su acento). La vecina conserva su y y su x: la fusión
/// no desplaza el renglón ni cambia su agrupación con los demás.
///
/// La vecina tiene que ser una línea con contenido real, no otro
/// fragmento (fusión v0.43): una ristra de caracteres sueltos sin
/// línea real que la ancle — la columna de «w» de
/// form-bad-fields-array — se colapsaría en una pseudo-palabra
/// («wwwwww») y el conteo de palabras caería (135 → 77). Y una
/// letra suelta solo se une a una línea de fórmula (fusión v0.43):
/// sin ese segundo freno la misma columna se pegaba entera a la
/// línea de cuerpo «I need another page» a través de la cadena
/// («pagewwww…», 135 → 109). La cadena de fórmula sigue
/// funcionando: cada fragmento se une directamente a la línea de
/// la fórmula cuando está en hueco de renglón. Si no hay vecina
/// real en hueco de renglón con solape, la línea se queda: no se
/// inventa ninguna unión.
pub(crate) fn fusionar_lineas_fragmento(
    mut lineas: Vec<Linea>,
    config: &Config,
) -> Vec<Linea> {
    loop {
        let mut fusiono = false;
        let mut i = 0usize;
        while i < lineas.len() {
            if !linea_es_fragmento(&lineas[i], config) {
                i += 1;
                continue;
            }
            let tam_frag = lineas[i].tamano;
            let (x0_frag, x1_frag) = rango_x_linea(&lineas[i]);
            // Vecina anterior o siguiente con hueco de renglón y
            // solape en x; la más cercana en vertical manda. El hueco
            // es la distancia mínima entre las baselines de ambas
            // líneas: la vecina puede llevar ya fragmentos fundidos a
            // varias alturas (una cadena 'ˆ' + 'f' + 'ˆ t ˆ t' de la
            // misma fórmula) y la distancia es a su fragmento más
            // cercano, no a su y principal. Un hueco de 0 (misma base,
            // partida por partir_lineas_tamano_mixto) también funde.
            let candidata = |j: usize, lineas: &[Linea]| -> Option<f32> {
                let vecina = &lineas[j];
                // (fusión v0.43) La vecina no puede ser otro
                // fragmento: sin una línea real que ancle la cadena,
                // los fragmentos se pegarían entre sí formando una
                // pseudo-palabra (ver el comentario de la función).
                if linea_es_fragmento(vecina, config) {
                    return None;
                }
                // (fusión v0.43) Una letra suelta solo se une a una
                // línea de fórmula: es una variable ('f'), no una
                // palabra. Sin este freno, la columna de «w» de
                // form-bad-fields-array se pegaba entera a la línea
                // «I need another page» (cada 'w' está a un renglón
                // del fragmento fundido anterior) y salía
                // «pagewwww…» (135 → 109 palabras). Los símbolos y
                // las piezas matemáticas no tienen este freno: el 'ˆ'
                // entre dos líneas de cuerpo sí se funde con ellas.
                if fragmento_es_letra_suelta(&lineas[i], config)
                    && !linea_es_formula(vecina)
                {
                    return None;
                }
                let mut hueco = f32::INFINITY;
                for f in &lineas[i].fragmentos {
                    for g in &vecina.fragmentos {
                        hueco = hueco.min((f.y - g.y).abs());
                    }
                }
                let umbral = 1.6 * tam_frag.max(vecina.tamano).max(8.0);
                if !hueco.is_finite() || hueco > umbral {
                    return None;
                }
                let (x0_v, x1_v) = rango_x_linea(vecina);
                // (v0.79, R99) Fila apilada, no pieza de la misma
                // línea: base a un renglón completo y solape en x
                // con el texto vecino (valor KPI sobre su etiqueta,
                // último renglón «38 %.»): fundir ordenando por x
                // entrelaza glifos de dos renglones.
                let solape_x = (x1_frag.min(x1_v) - x0_frag.max(x0_v)).max(0.0);
                // Guarda: solo si el fragmento trae dígito y la
                // vecina no es línea de fórmula; una pieza de
                // fórmula (letra variable, acento, número de
                // ecuación «(1)») sí vive a un renglón de su
                // ecuación y debe fundirse con ella.
                let trae_digito = !linea_es_formula(vecina)
                    && lineas[i]
                        .fragmentos
                        .iter()
                        .any(|f| f.texto.chars().any(|c| c.is_ascii_digit()));
                if trae_digito
                    && hueco > 0.9 * tam_frag.min(vecina.tamano)
                    && solape_x > 0.5 * (x1_frag - x0_frag).max(1.0)
                {
                    return None;
                }
                // Misma columna: solape en x, o casi (el fragmento
                // puede quedar justo detrás del final de la línea,
                // a menos de un tamaño; más lejos es otra columna).
                let tol_x = 2.0f32.max(tam_frag.max(vecina.tamano));
                if x1_frag < x0_v - tol_x || x0_frag > x1_v + tol_x {
                    return None;
                }
                Some(hueco)
            };
            let ant = if i > 0 { candidata(i - 1, &lineas) } else { None };
            let sig = if i + 1 < lineas.len() {
                candidata(i + 1, &lineas)
            } else {
                None
            };
            let hacia_atras = match (ant, sig) {
                (Some(h_a), Some(h_s)) => h_a <= h_s,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => {
                    i += 1;
                    continue;
                }
            };
            let frag = lineas.remove(i);
            let idx_vecina = if hacia_atras { i - 1 } else { i };
            let vecina = &mut lineas[idx_vecina];
            vecina.fragmentos.extend(frag.fragmentos);
            vecina
                .fragmentos
                .sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
            vecina.tamano = vecina
                .fragmentos
                .iter()
                .map(|f| f.tamano)
                .fold(0.0f32, f32::max);
            // La vecina conserva su x y su y (ver arriba): no se
            // recalculan desde los fragmentos.
            fusiono = true;
            // No se avanza: en i quedó la línea siguiente, que puede
            // ser otro fragmento de la misma cadena.
        }
        if !fusiono {
            break;
        }
    }
    lineas
}

/// ¿La línea es la continuación del título que se está agrupando
/// (v0.43, punto 6)? Un título envuelto en dos renglones se parte en
/// dos párrafos porque cada renglón empieza en otra x (título
/// centrado: el renglón corto va más a la derecha) y la agrupación
/// exige |x - x0| ≤ 10 pt. La continuación se reconoce sin confundirla
/// con un título nuevo o con el cuerpo que sigue al título: el
/// párrafo abierto tiene forma de título corto (1 línea, ≤8 palabras
/// CONTANDO la continuación, tamaño de título menor o todo en negrita
/// —nunca un H1 por tamaño—), la línea trae el mismo tamaño (±1 pt:
/// el cuerpo suele ir 1,5–2 pt por debajo del título y no es la
/// continuación), la misma negrita y el mismo color, está a un hueco
/// de renglón, empieza por minúscula (es la continuación de la frase,
/// no un título nuevo, que empieza en mayúscula) y el párrafo abierto
/// no termina en punto de frase ('.', '?' o '!'). El caso medido es el
/// Cosmos p. 126: 'SN1993J: Interacción' + 'con el medio' (11,5 pt,
/// negrita, azul 1948A0, 5 palabras juntas) salían como dos Heading 2;
/// con esta regla es un solo título. El tope es 8 palabras juntas y no
/// 10: con 10, la regla se tragaba títulos reales con su primera línea
/// de cuerpo (2404 '1.1 Datasets and Training and Testing', UMURF
/// 'References . M. Gallagher…') y un título de tabla de 10 palabras
/// (268346 'No. 1017. Retail Trade…' + '1998 and 1999') se unía y
/// luego encadenaba la nota entre corchetes en un párrafo Normal. Un
/// título envuelto de 9–10 palabras no se une: queda partido como en
/// v0.42 (sin pérdida, solo sin fusionar). Un título real corto que
/// sigue a otro título ('La pista' tras 'El final') empieza en
/// mayúscula y no se une.
/// (v0.60, R10) Título suelto: una línea (o dos, título envuelto)
/// toda en negrita y mayor que el cuerpo no se fusiona con la línea
/// de cuerpo que le sigue aunque el hueco y la x coincidan: el título
/// es su propio párrafo. La entrante es cuerpo si es ≥1,5 pt menor
/// que el título o no va en negrita; una segunda línea del título
/// envuelto es del mismo tamaño y en negrita, y no dispara. Sin
/// cuerpo medido (0.0) no se aplica.
/// (v0.61, R17) Encabezado numerado: un renglón en negrita que
/// empieza por un número de sección (N. / N.N. / N.N.N., 1–3
/// componentes) y es mayor que el cuerpo es un encabezado, no un
/// ítem de lista: el número es parte del título, no un marcador que
/// quitar. Un ítem de lista real va a tamaño de cuerpo y sin negrita
/// completa; un encabezado corto (≤10 palabras, la forma de título
/// de `titulo_por_negrita`) a 11 pt sobre cuerpo de 10 pt es «2.2.»,
/// no un sub-ítem.
fn es_encabezado_numerado(
    linea: &Linea,
    marcador: &Marcador,
    tam_cuerpo_pagina: f32,
    config: &Config,
) -> bool {
    if !marcador.numerada
        || marcador.componentes.is_empty()
        || marcador.componentes.len() > 3
    {
        return false;
    }
    // Mayor que el cuerpo pero por debajo del umbral de título: a
    // partir del umbral el título numerado sigue el camino R10
    // (ítem de lista con Heading, número generado por Word); por
    // debajo es R17 (párrafo Heading con número literal). (v0.62,
    // R24: la ventana era (cuerpo, cuerpo+1,5) y dejaba fuera el
    // «4. …» a 12 pt sobre cuerpo de 10 pt; el R10 de 13 pt queda
    // fuera porque 13 no es < 13.)
    if tam_cuerpo_pagina <= 0.0
        || linea.tamano <= tam_cuerpo_pagina
        || linea.tamano >= config.titulo_umbral_pt
    {
        return false;
    }
    let cs = linea.corridas(config);
    if cs.is_empty()
        || !cs
            .iter()
            .filter(|c| !c.texto.trim().is_empty())
            .all(|c| c.negrita)
    {
        return false;
    }
    let texto = texto_linea(linea, config);
    let palabras = texto.split_whitespace().count();
    palabras > 0 && palabras <= 10
}

fn es_titulo_suelto(
    actual: &[Linea],
    linea: &Linea,
    tam_cuerpo_pagina: f32,
    config: &Config,
) -> bool {
    // (v0.61, R17) Encabezado numerado: una sola línea en negrita
    // con número de sección y mayor que el cuerpo no se fusiona con
    // el cuerpo que le sigue. El +1,5 pt de abajo no lo cubre: un
    // «2.2.» a 11 pt sobre cuerpo de 10 pt es encabezado, no cuerpo.
    if actual.len() == 1 {
        if let Some(m) = marcador_de_linea(&actual[0], config) {
            if es_encabezado_numerado(&actual[0], &m, tam_cuerpo_pagina, config) {
                return true;
            }
        }
    }
    if actual.is_empty() || actual.len() > 2 || tam_cuerpo_pagina <= 0.0 {
        return false;
    }
    let tam_max_actual = actual
        .iter()
        .map(|l| l.tamano)
        .fold(0.0f32, f32::max);
    if tam_max_actual < tam_cuerpo_pagina + 1.5 {
        return false;
    }
    let todo_negrita = |l: &Linea| {
        let cs = l.corridas(config);
        !cs.is_empty()
            && cs.iter()
                .filter(|c| !c.texto.trim().is_empty())
                .all(|c| c.negrita)
    };
    if !actual.iter().all(|l| todo_negrita(l)) {
        return false;
    }
    tam_max_actual - linea.tamano >= 1.5 || !todo_negrita(linea)
}

fn es_continuacion_titulo(
    actual: &[Linea],
    linea: &Linea,
    tam_cuerpo_pagina: f32,
    config: &Config,
) -> bool {
    if actual.len() != 1 {
        return false;
    }
    if linea.capitular.is_some() || marcador_de_linea(linea, config).is_some() {
        return false;
    }
    let prev = actual.last().unwrap();
    // Mismo tamaño con margen estrecho (±1 pt): el cuerpo va 1,5–2 pt
    // por debajo del título.
    let mismo_tamano = (linea.tamano - prev.tamano).abs() <= 1.0;
    let hueco = linea.y - prev.y;
    let cerca = hueco > 0.0 && hueco <= 1.6 * prev.tamano.max(8.0);
    if !mismo_tamano || !cerca {
        return false;
    }
    // Forma de título corto y nunca H1 por tamaño.
    let tam_max_actual = actual
        .iter()
        .map(|l| l.tamano)
        .fold(0.0f32, f32::max);
    if !matches!(
        nivel_titulo_por_tamano(tam_max_actual, tam_cuerpo_pagina),
        None | Some(Estilo::Titulo2)
    ) {
        return false;
    }
    let texto_actual: String = actual
        .iter()
        .flat_map(|l| l.fragmentos.iter().map(|f| f.texto.as_str()))
        .collect();
    let texto_linea_nueva: String = linea
        .fragmentos
        .iter()
        .map(|f| f.texto.as_str())
        .collect();
    // El título envuelto sigue siendo título al juntarlo: ≤8
    // palabras entre los dos renglones. Más es un título seguido de
    // su primera línea de cuerpo (o de su nota, en una tabla).
    let palabras_juntas = texto_actual.split_whitespace().count()
        + texto_linea_nueva.split_whitespace().count();
    if palabras_juntas == 0 || palabras_juntas > 8 {
        return false;
    }
    let negrita = |ls: &[Linea]| {
        ls.iter()
            .flat_map(|l| l.fragmentos.iter())
            .filter(|f| !f.texto.trim().is_empty())
            .all(|f| f.negrita)
    };
    let negrita_actual = negrita(actual);
    let negrita_linea = negrita(std::slice::from_ref(linea));
    if negrita_actual != negrita_linea {
        return false;
    }
    let titulo_por_tamano = matches!(
        nivel_titulo_por_tamano(tam_max_actual, tam_cuerpo_pagina),
        Some(Estilo::Titulo2)
    );
    let titulo_por_negrita = negrita_actual
        && tam_cuerpo_pagina > 0.0
        && tam_max_actual + 0.5 >= tam_cuerpo_pagina;
    if !titulo_por_tamano && !titulo_por_negrita {
        return false;
    }
    // Mismo color (el título azul y su continuación van en el mismo
    // color; el cuerpo que sigue, en negro).
    let color_de = |l: &Linea| {
        l.fragmentos
            .iter()
            .find(|f| !f.texto.trim().is_empty())
            .and_then(|f| f.color)
    };
    if color_de(prev) != color_de(linea) {
        return false;
    }
    // La línea continúa la frase: empieza por minúscula.
    let texto_linea_str: String = linea
        .fragmentos
        .iter()
        .map(|f| f.texto.as_str())
        .collect();
    match texto_linea_str.chars().find(|c| c.is_alphabetic()) {
        Some(c) if c.is_lowercase() => {}
        _ => return false,
    }
    // El párrafo abierto no termina en punto de frase.
    if let Some(ultimo) = texto_actual.trim_end().chars().last() {
        if matches!(ultimo, '.' | '?' | '!') {
            return false;
        }
    }
    true
}

/// Info de un párrafo de una sola línea alineado a la derecha, para
/// la herencia de la alineación (v0.45, WC): (tamaño, centro, base,
/// todo en negrita, palabras, termina en ./ ? / !).
type InfoDerecha = (f32, f32, f32, bool, usize, bool);

/// Info de alineación derecha de una línea (para `continua_derecha`).
fn info_derecha(l: &Linea) -> InfoDerecha {
    let x0 = l.fragmentos.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
    let x1 = l
        .fragmentos
        .iter()
        .map(|f| f.x + f.ancho)
        .fold(0.0f32, f32::max);
    let texto: String = l
        .fragmentos
        .iter()
        .map(|f| f.texto.as_str())
        .collect();
    let negrita = l
        .fragmentos
        .iter()
        .filter(|f| !f.texto.trim().is_empty())
        .all(|f| f.negrita);
    (
        l.tamano,
        (x0 + x1) / 2.0,
        l.y,
        negrita,
        texto.split_whitespace().count(),
        texto.trim_end().ends_with(['.', '?', '!']),
    )
}

/// ¿La línea `l` es la continuación de un rótulo alineado a la
/// derecha (v0.45, WC)? Dos renglones de una misma etiqueta envuelta
/// («PADRÓN ACTUALIZADO» / «AL 31/05/23» del padrón): el segundo
/// renglón no llega por sí solo al borde derecho del área, así que
/// `sangria_derecha` no lo alinea; hereda la alineación del primero.
/// Mismo tamaño (±1 pt), misma negrita, baselines a ≤1.6× el tamaño,
/// centros a ≤2 pt, ≤10 palabras entre los dos, y el primero no
/// termina en ./ ? / !. Devuelve la x1 del renglón (para la sangría
/// exacta) si continúa, None si no.
fn continua_derecha(ultimo: InfoDerecha, l: &Linea) -> Option<f32> {
    let (tam, centro, y, negrita, palabras, termina_punto) = ultimo;
    if termina_punto || (l.tamano - tam).abs() > 1.0 {
        return None;
    }
    let x0 = l.fragmentos.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
    let x1 = l
        .fragmentos
        .iter()
        .map(|f| f.x + f.ancho)
        .fold(0.0f32, f32::max);
    if !x0.is_finite() || x1 <= x0 {
        return None;
    }
    if ((x0 + x1) / 2.0 - centro).abs() > 2.0 || l.y - y > 1.6 * tam.max(8.0) {
        return None;
    }
    let negrita_l = l
        .fragmentos
        .iter()
        .filter(|f| !f.texto.trim().is_empty())
        .all(|f| f.negrita);
    if negrita_l != negrita {
        return None;
    }
    let palabras_l: usize = l
        .fragmentos
        .iter()
        .map(|f| f.texto.as_str())
        .collect::<String>()
        .split_whitespace()
        .count();
    if palabras + palabras_l > 10 {
        return None;
    }
    Some(x1)
}

/// Despromoción de fragmentos que llegaron a título (v0.43, punto 6):
/// post-pase sobre los bloques ya agrupados de lineas_a_parrafos.
/// Un título real nunca es mucho MÁS PEQUEÑO que el cuerpo ni está
/// hecho solo de símbolos: lo que cumple eso es micro-texto de tabla
/// o una pieza de fórmula que la fusión de líneas no alcanzó (porque
/// no tenía vecina en hueco de renglón). Tres casos, todos con
/// guardas (nunca lista, capitular ni pie de figura):
/// - (a) micro-texto: Titulo2 a ≤ 7 pt y ≤ 12 palabras ('mg /L' a
///   5,5 pt, 'Foot Candles' a 5 pt, 'Index Value' a 4,5 pt en UMURF;
///   filas de tabla a 6 pt en 268346). El umbral es absoluto porque
///   el modal de la página lo arrastra la propia tabla (una página
///   dominada por una tabla a 5,5 pt tiene el modal en 5,5 pt y la
///   comparación relativa no distingue). Un título real a ≤ 7 pt
///   exigiría un cuerpo de ≤ 6 pt, que no existe en el corpus.
/// - (b) línea solo matemática: Titulo2 sin ninguna palabra de 2+
///   letras y con un símbolo matemático ('L = 0.01L', '(D , N) + L
///   (D , D ) + L (N, N )'). Un título real trae palabras.
/// - (c) filas de tabla consecutivas: ≥3 Titulo2 seguidos del mismo
///   tamaño (±1 pt) y la misma negrita, con al menos 2 que traigan
///   guía de puntos ('....') o ≥3 tokens numéricos, se funden en un
///   solo párrafo Normal. Un título real nunca viene en rachas de ≥3
///   idénticos con números (los encabezados numerados '4.1', '4.2'
///   traen como mucho 1–2 números y ninguna guía de puntos; las
///   líneas de autor traen dígitos pegados a letras, no tokens
///   numéricos).
/// Devuelve cuántos bloques se despromocionaron o fusionaron.
pub(crate) fn despromocionar_fragmentos(bloques: &mut Vec<(Bloque, f32)>) -> usize {
    let texto_corridas = |corridas: &[Corrida]| -> String {
        corridas.iter().map(|c| c.texto.as_str()).collect()
    };
    let palabras = |corridas: &[Corrida]| -> usize {
        texto_corridas(corridas).split_whitespace().count()
    };
    let tam_max = |corridas: &[Corrida]| -> f32 {
        corridas.iter().map(|c| c.tamano).fold(0.0f32, f32::max)
    };
    let todo_negrita = |corridas: &[Corrida]| -> bool {
        !corridas.is_empty()
            && corridas
                .iter()
                .filter(|c| !c.texto.trim().is_empty())
                .all(|c| c.negrita)
    };
    let tokens_numericos = |corridas: &[Corrida]| -> usize {
        texto_corridas(corridas)
            .split_whitespace()
            .filter(|t| {
                let limpio: String = t
                    .chars()
                    .filter(|c| c.is_ascii_digit())
                    .collect();
                !limpio.is_empty()
                    && limpio.len() == t.chars().filter(|c| !matches!(c, ',' | '.' | '-' | ' ')).count()
            })
            .count()
    };
    let es_fila_tabla = |corridas: &[Corrida]| -> bool {
        let texto = texto_corridas(corridas);
        texto.contains("..") || tokens_numericos(corridas) >= 3
    };
    let mut despromocionados = 0usize;
    // Pase 1 — (c) rachas de filas de tabla: ≥3 Titulo2 seguidos,
    // mismo tamaño y misma negrita, al menos 2 con pinta de fila.
    // Va ANTES del pase por bloques: una fila de puros números
    // ('1999-2000') también cumpliría (b), y si (b) la
    // despromocionara primero la racha se rompería y las filas
    // quedarían como párrafos sueltos en vez de uno solo.
    let mut i = 0usize;
    while i < bloques.len() {
        let inicio = i;
        let mut fin = i;
        let mut tam_ref: Option<f32> = None;
        let mut negrita_ref: Option<bool> = None;
        let mut filas = 0usize;
        while fin < bloques.len() {
            let (ok, tam, negr, es_fila) = match &bloques[fin].0 {
                Bloque::Parrafo {
                    corridas,
                    estilo,
                    lista,
                    capitular,
                    keep_next,
                    ..
                } if *estilo == Estilo::Titulo2
                    && lista.is_none()
                    && capitular.is_none()
                    && !*keep_next =>
                {
                    (
                        true,
                        tam_max(corridas),
                        todo_negrita(corridas),
                        es_fila_tabla(corridas),
                    )
                }
                _ => (false, 0.0, false, false),
            };
            if !ok {
                break;
            }
            match (tam_ref, negrita_ref) {
                (Some(t), Some(n)) if (tam - t).abs() > 1.0 || negr != n => break,
                _ => {
                    tam_ref.get_or_insert(tam);
                    negrita_ref.get_or_insert(negr);
                }
            }
            if es_fila {
                filas += 1;
            }
            fin += 1;
        }
        if fin - inicio >= 3 && filas >= 2 {
            // Fusiona la racha en el primer bloque, como Normal, con
            // un espacio entre filas (mismo truco que
            // fusionar_fragmentos).
            let k = inicio + 1;
            while k < fin {
                let extra = match bloques.remove(k) {
                    (Bloque::Parrafo { corridas, .. }, _) => corridas,
                    _ => unreachable!(),
                };
                if let Bloque::Parrafo {
                    corridas, estilo, ..
                } = &mut bloques[inicio].0
                {
                    let necesita_espacio = corridas
                        .last()
                        .map(|c| !c.texto.ends_with(char::is_whitespace))
                        .unwrap_or(false)
                        && extra
                            .first()
                            .map(|c| !c.texto.starts_with(char::is_whitespace))
                            .unwrap_or(false);
                    if necesita_espacio {
                        if let Some(ultima) = corridas.last().cloned() {
                            let mut espacio = ultima;
                            espacio.texto = " ".to_string();
                            corridas.push(espacio);
                        }
                    }
                    corridas.extend(extra);
                    *estilo = Estilo::Normal;
                }
                fin -= 1;
                // No se avanza k: en k quedó el bloque siguiente.
            }
            despromocionados += 1;
            i = inicio + 1;
            continue;
        }
        i += 1;
    }
    // Pase 2 — (a) micro-texto y (b) solo matemática, bloque a bloque.
    for (bloque, _) in bloques.iter_mut() {
        let demote = match bloque {
            Bloque::Parrafo {
                corridas,
                estilo,
                lista,
                capitular,
                keep_next,
                ..
            } if *estilo == Estilo::Titulo2
                && lista.is_none()
                && capitular.is_none()
                && !*keep_next =>
            {
                let t = tam_max(corridas);
                let texto = texto_corridas(corridas);
                let sin_espacios = texto.chars().filter(|c| !c.is_whitespace()).count();
                // (a) micro-texto.
                (t <= 7.0 && palabras(corridas) <= 12)
                    // (b) solo matemática, sin palabras: con un
                    // símbolo matemático de verdad (el espacio no
                    // cuenta: '2000 2001 2002' sin más no se toca).
                    || (sin_espacios >= 2
                        && !tiene_palabra(&texto)
                        && texto
                            .chars()
                            .any(|c| !c.is_whitespace() && es_simbolo_matematico(c)))
            }
            _ => false,
        };
        if demote {
            if let Bloque::Parrafo { estilo, .. } = bloque {
                *estilo = Estilo::Normal;
            }
            despromocionados += 1;
        }
    }
    despromocionados
}

/// Fusionar fragmentos (v0.43, punto 4): un párrafo de 1–2 caracteres
/// que es solo símbolos se funde con el párrafo normal vecino más
/// cercano en vertical.
///
/// Por qué existe: en el PDF, un acento circunflejo, una tilde o un
/// adorno (ˆ ˜ ✦) son objetos de texto propios en su propia línea; al
/// agrupar quedan como párrafo propio y, como su tamaño es grande,
/// suben a título (arXiv 2404.15506v4: 11 fragmentos así en H2). No
/// son títulos: son piezas de la fórmula o del adorno de la página.
///
/// Reglas (todas deben cumplirse; las dos descartadas con evidencia
/// están en el informe de la versión: «≤2 caracteres → Normal»
/// mataría 42 encabezados reales del corpus, y «≥50% tokens
/// numéricos» cazaría filas de tabla pero también autores y etiquetas
/// de ejes):
/// - el párrafo tiene 1–2 caracteres sin contar espacios, y NINGUNO
///   es letra o número (solo símbolos: ˆ ˜ ✦ ∗ ′ …; los acentos
///   modificadores ˆ ˜ cuentan como símbolos aunque Rust los clasifique
///   como letras modificadoras). Una letra o un número solo ('f', 'I',
///   '3') NO se fusiona: puede ser una variable matemática, un número
///   de sección o un folio.
/// - no es capitular, ni lista, ni keepNext (pie de figura).
/// - el vecino es un párrafo Normal con texto (no un título, no vacío).
/// - el hueco vertical al vecino es de renglón (≤ 1,6 × el tamaño
///   mayor): un título real o un folio están más lejos del cuerpo.
/// - se funde con el vecino más cercano (anterior o siguiente); el
///   texto se une con un espacio si la juntura no trae ya blanco.
/// Devuelve cuántos fragmentos se fusionaron.
pub(crate) fn fusionar_fragmentos(bloques: &mut Vec<(Bloque, f32)>) -> usize {
    // ¿El párrafo es un fragmento de solo símbolos? Ver
    // es_simbolo_suelto: los acentos modificadores ˆ ˜ cuentan como
    // símbolos aunque Rust los clasifique como letras modificadoras.
    let es_simbolo = |c: char| -> bool { es_simbolo_suelto(c) };
    let es_fragmento = |b: &Bloque| -> Option<(f32, f32)> {
        if let Bloque::Parrafo {
            corridas,
            estilo: _,
            lista,
            capitular,
            keep_next,
            fin,
            ..
        } = b
        {
            if lista.is_some() || capitular.is_some() || *keep_next {
                return None;
            }
            let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
            let simbolos: Vec<char> =
                texto.chars().filter(|c| !c.is_whitespace()).collect();
            if simbolos.is_empty() || simbolos.len() > 2 {
                return None;
            }
            if simbolos.iter().any(|c| !es_simbolo(*c)) {
                return None;
            }
            let tam_max = corridas
                .iter()
                .map(|c| c.tamano)
                .fold(0.0f32, f32::max);
            Some((fin.0, tam_max))
        } else {
            None
        }
    };
    // ¿El párrafo puede recibir el fragmento? Normal, con texto, sin
    // lista ni capitular ni keepNext.
    let es_vecino = |b: &Bloque| -> Option<(f32, f32)> {
        if let Bloque::Parrafo {
            corridas,
            estilo,
            lista,
            capitular,
            keep_next,
            fin,
            ..
        } = b
        {
            if *estilo != Estilo::Normal
                || lista.is_some()
                || capitular.is_some()
                || *keep_next
            {
                return None;
            }
            if corridas.iter().all(|c| c.texto.trim().is_empty()) {
                return None;
            }
            let tam_max = corridas
                .iter()
                .map(|c| c.tamano)
                .fold(0.0f32, f32::max);
            Some((fin.0, tam_max))
        } else {
            None
        }
    };
    let mut fusionados = 0usize;
    let mut i = 0usize;
    while i < bloques.len() {
        let (y_frag, tam_frag) = match es_fragmento(&bloques[i].0) {
            Some(v) => v,
            None => {
                i += 1;
                continue;
            }
        };
        let y_ini_frag = bloques[i].1;
        // Vecino anterior: hueco = primera baseline del fragmento
        // menos última baseline del vecino (debe ser un renglón).
        let ant = if i > 0 {
            match es_vecino(&bloques[i - 1].0) {
                Some((fin_ant, tam_ant)) => {
                    let hueco = y_ini_frag - fin_ant;
                    let umbral = 1.6 * tam_frag.max(tam_ant).max(8.0);
                    if hueco > 0.0 && hueco <= umbral {
                        Some((hueco, true))
                    } else {
                        None
                    }
                }
                None => None,
            }
        } else {
            None
        };
        // Vecino siguiente: hueco = primera baseline del siguiente
        // menos última baseline del fragmento.
        let sig = if i + 1 < bloques.len() {
            match es_vecino(&bloques[i + 1].0) {
                Some((_, tam_sig)) => {
                    let y_ini_sig = bloques[i + 1].1;
                    let hueco = y_ini_sig - y_frag;
                    let umbral = 1.6 * tam_frag.max(tam_sig).max(8.0);
                    if hueco > 0.0 && hueco <= umbral {
                        Some((hueco, false))
                    } else {
                        None
                    }
                }
                None => None,
            }
        } else {
            None
        };
        let hacia_atras = match (ant, sig) {
            (Some((h_a, _)), Some((h_s, _))) => h_a <= h_s,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => {
                i += 1;
                continue;
            }
        };
        // Sacar las corridas del fragmento y unirlas al vecino con un
        // espacio si la juntura no trae ya blanco.
        let frag = match bloques.remove(i) {
            (Bloque::Parrafo { corridas, .. }, _) => corridas,
            _ => unreachable!(),
        };
        let idx_vecino = if hacia_atras { i - 1 } else { i };
        if let Bloque::Parrafo { corridas, .. } = &mut bloques[idx_vecino].0 {
            if hacia_atras {
                let necesita_espacio = corridas
                    .last()
                    .map(|c| !c.texto.ends_with(char::is_whitespace))
                    .unwrap_or(false)
                    && frag
                        .first()
                        .map(|c| !c.texto.starts_with(char::is_whitespace))
                        .unwrap_or(false);
                if necesita_espacio {
                    if let Some(ultima) = corridas.last().cloned() {
                        let mut espacio = ultima;
                        espacio.texto = " ".to_string();
                        corridas.push(espacio);
                    }
                }
                corridas.extend(frag);
            } else {
                let necesita_espacio = frag
                    .last()
                    .map(|c| !c.texto.ends_with(char::is_whitespace))
                    .unwrap_or(false)
                    && corridas
                        .first()
                        .map(|c| !c.texto.starts_with(char::is_whitespace))
                        .unwrap_or(false);
                if necesita_espacio {
                    if let Some(primera) = corridas.first().cloned() {
                        let mut espacio = primera;
                        espacio.texto = " ".to_string();
                        let mut nuevo = frag;
                        nuevo.push(espacio);
                        nuevo.extend(corridas.iter().cloned());
                        *corridas = nuevo;
                        fusionados += 1;
                        continue;
                    }
                }
                let mut nuevo = frag;
                nuevo.extend(corridas.iter().cloned());
                *corridas = nuevo;
            }
        }
        fusionados += 1;
        // No avanzar: en i quedó el bloque siguiente al fragmento, que
        // puede ser otro fragmento de la misma cadena.
    }
    fusionados
}

/// Color dominante (hex) del degradado que cubre al menos la mitad
/// de un área (x0, y0, x1, y1, desde arriba), si lo hay. Un degradado
/// no cabe en un .docx: se aproxima con su color dominante.
pub(crate) fn sombreado_de_area(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    degradados: &[crate::pdf_entrada::Degradado],
    config: &Config,
) -> Option<String> {
    let area = (x1 - x0).max(1.0) * (y1 - y0).max(1.0);
    let mut mejor: Option<(f32, String)> = None;
    for d in degradados {
        let ix0 = d.x0.max(x0);
        let ix1 = d.x1.min(x1);
        let iy0 = d.y0.max(y0);
        let iy1 = d.y1.min(y1);
        if ix1 <= ix0 || iy1 <= iy0 {
            continue;
        }
        let solape = (ix1 - ix0) * (iy1 - iy0);
        if mejor.as_ref().map(|(m, _)| solape > *m).unwrap_or(true) {
            mejor = Some((solape, d.hex()));
        }
    }
    match mejor {
        Some((solape, hex)) if solape / area >= config.solape_figura => Some(hex),
        _ => None,
    }
}

/// Luminancia relativa WCAG de un color RGB (0-255).
pub(crate) fn luminancia_relativa((r, g, b): (u8, u8, u8)) -> f32 {
    let lin = |c: u8| {
        let v = c as f32 / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// Contraste WCAG entre dos luminancias (1.0 = iguales, 21.0 = máximo).
pub(crate) fn contraste(l1: f32, l2: f32) -> f32 {
    let (a, b) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (a + 0.05) / (b + 0.05)
}

/// Hex RRGGBB -> RGB. None si no son 6 dígitos hexadecimales.
pub(crate) fn rgb_de_hex(hex: &str) -> Option<(u8, u8, u8)> {
    let h = hex.as_bytes();
    if h.len() != 6 {
        return None;
    }
    let d = |c: u8| (c as char).to_digit(16).map(|v| v as u8);
    Some((
        d(h[0])? * 16 + d(h[1])?,
        d(h[2])? * 16 + d(h[3])?,
        d(h[4])? * 16 + d(h[5])?,
    ))
}

/// Texto de unas líneas de celda y el color de su texto dominante
/// (ponderado por caracteres; None = negro por defecto). `hay_texto`
/// es false si ninguna corrida trae texto no vacío.
pub(crate) fn texto_y_color(lineas: &[Vec<Corrida>]) -> (bool, Option<(u8, u8, u8)>) {
    let mut hay = false;
    let mut conteo: Vec<((u8, u8, u8), usize)> = Vec::new();
    for linea in lineas {
        for c in linea {
            if !c.texto.trim().is_empty() {
                hay = true;
            }
            let rgb = c.color.unwrap_or((0, 0, 0));
            let peso = c.texto.chars().count().max(1);
            if let Some(e) = conteo.iter_mut().find(|(col, _)| *col == rgb) {
                e.1 += peso;
            } else {
                conteo.push((rgb, peso));
            }
        }
    }
    let color = conteo.into_iter().max_by_key(|(_, n)| *n).map(|(c, _)| c);
    (hay, color)
}

/// ¿Puede este relleno ser el fondo del texto de la celda? (v0.20)
/// Un relleno solo es fondo si la celda trae texto Y el texto se lee
/// sobre él (contraste WCAG >= 4.5, el de texto normal). Sin texto, el
/// sombreado pinta un bloque de color vacío donde el original trae una
/// figura o nada (el Cosmos: 918 de 1.078 celdas azules estaban vacías
/// y salían como rectángulos azules gigantes). Con texto negro sobre
/// azul fuerte (contraste 3.0), el original trae ese texto sobre
/// blanco: el rectángulo azul es el fondo de la figura de al lado, no
/// de la celda. El texto blanco sobre azul (7.0) sí es fondo real y se
/// conserva. Solo se aplica al sombreado de CELDA (rellenos sólidos,
/// color exacto); el de párrafo viene de degradados, cuyo dominante es
/// una aproximación y no admite esta prueba.
/// ¿Es este fondo casi blanco para un texto oscuro? (v0.43, punto 6)
/// Luminancia relativa > 0,8 con texto oscuro (legible sobre blanco,
/// contraste >= 4,5): el sombreado no aporta nada y tiñe el párrafo
/// del color del panel que hay detrás de su tarjeta blanca (el título
/// de la portada salía con sombreado gris claro C9CCCE en vez de sobre
/// su tarjeta blanca).
pub(crate) fn es_fondo_casi_blanco(
    hex: &str,
    color_texto: Option<(u8, u8, u8)>,
    hay_texto: bool,
) -> bool {
    if !hay_texto {
        return false;
    }
    let Some(fondo) = rgb_de_hex(hex) else {
        return false;
    };
    let texto = color_texto.unwrap_or((0, 0, 0));
    luminancia_relativa(fondo) > 0.8
        && contraste(luminancia_relativa(texto), luminancia_relativa((255, 255, 255)))
            >= 4.5
}

pub(crate) fn fondo_valido_para_texto(hex: &str, color_texto: Option<(u8, u8, u8)>, hay_texto: bool) -> bool {
    if !hay_texto {
        return false;
    }
    let Some(fondo) = rgb_de_hex(hex) else {
        return false;
    };
    let texto = color_texto.unwrap_or((0, 0, 0));
    contraste(luminancia_relativa(texto), luminancia_relativa(fondo)) >= 4.5
}

/// Saturación de un color RGB (0-255): diferencia entre su canal
/// mayor y su canal menor. El dorado pálido DBCA86 tiene 85; un
/// verde puro 00FF00, 255; un amarillo F5E915, 224.
fn saturacion((r, g, b): (u8, u8, u8)) -> u8 {
    r.max(g).max(b) - r.min(g).min(b)
}

/// ¿Es este color demasiado claro para leerse sobre blanco? (v0.21;
/// umbral 0,5 desde v0.48, W4-2; guarda de saturación v0.49, W5)
/// Luminancia relativa WCAG > 0,5 Y saturación ≤ 128: contraste con
/// blanco < 2:1 — un dorado DBCA86 (L=0,59, sat 85) o un gris claro
/// se lee pálido sobre blanco, no invisible pero casi; un gris
/// A6A6A6 (L=0,38, 2,4:1) se conserva. La luminancia sola no separa
/// el dorado del color vivo: un verde 00FF00 (L=0,72, sat 255) y un
/// amarillo F5E915 (L=0,78, sat 224) son MÁS claros que el dorado y
/// se oscurecían con el umbral 0,5 solo (GeoTopo: 34 corridas); con
/// la guarda se conservan, porque en ellos el color distingue
/// elementos (glifos y fragmentos de fórmulas). Un texto de ese
/// color sin fondo es invisible o pálido en el Word.
pub(crate) fn es_color_claro(color: (u8, u8, u8)) -> bool {
    luminancia_relativa(color) > 0.5 && saturacion(color) <= 128
}

/// Oscurece a negro (color por defecto) las corridas de texto claro
/// de una lista. Devuelve true si cambió alguna.
pub(crate) fn oscurecer_corridas_claras(corridas: &mut [Corrida]) -> bool {
    let mut cambio = false;
    for c in corridas.iter_mut() {
        if let Some(color) = c.color {
            if es_color_claro(color) {
                c.color = None;
                cambio = true;
            }
        }
    }
    cambio
}

/// ¿Dista este color menos de 60 (suma de diferencias por canal) del
/// fondo? (v0.48, W4-2) Un texto del color de su propio fondo es
/// invisible en el propio PDF: dorado DBCA86 sobre dorado DBCA86
/// dista 0; blanco sobre dorado dista 210 y se conserva.
fn color_cercano_a_fondo(color: (u8, u8, u8), fondo: (u8, u8, u8)) -> bool {
    (color.0 as i32 - fondo.0 as i32).abs()
        + (color.1 as i32 - fondo.1 as i32).abs()
        + (color.2 as i32 - fondo.2 as i32).abs()
        < 60
}

/// Oscurece a negro las corridas de texto cuyo color es casi el de su
/// fondo. Devuelve true si cambió alguna.
pub(crate) fn oscurecer_corridas_cercanas_a_fondo(
    corridas: &mut [Corrida],
    fondo: (u8, u8, u8),
) -> bool {
    let mut cambio = false;
    for c in corridas.iter_mut() {
        if let Some(color) = c.color {
            if color_cercano_a_fondo(color, fondo) {
                c.color = None;
                cambio = true;
            }
        }
    }
    cambio
}

/// ¿El resaltado de Word que lleva la corrida es un fondo oscuro
/// que sobrevive en la salida? (v0.88, R136) Un texto blanco con
/// resaltado azul o negro se lee sobre el resaltado aunque se quite
/// la banda; con resaltado amarillo o gris claro, no.
fn resaltado_oscuro(resaltado: &Option<String>) -> bool {
    matches!(
        resaltado.as_deref(),
        Some(
            "blue" | "darkBlue" | "darkCyan" | "darkGreen" | "darkMagenta" | "darkRed"
                | "darkYellow" | "darkGray" | "black" | "red" | "magenta"
        )
    )
}

/// Re-comprobación de contraste tras quitar fondos (v0.88, R136).
/// Qué pasa: el oscurecimiento de texto claro corre durante la
/// reconstrucción, cuando la banda, el cuadro o el sombreado aún
/// existen, y el modo limpio quita esos fondos después sin que nadie
/// re-compruebe el contraste: el título blanco sobre banda azul
/// quedaba blanco sobre blanco, pérdida silenciosa. Por qué: el
/// contraste se comprobaba antes de quitar el fondo y nunca después.
/// Esta función se llama al final de `normalizar_modo_limpio`, con el
/// fondo RESULTANTE: `fondo` es el que sobrevive en la salida
/// (sombreado de celda, relleno de forma) o None si el texto queda
/// sobre la página blanca (banda eliminada, cuadro desenvuelto,
/// sombreado de párrafo que el escritor omite en limpio, membrete
/// llevado a imagen en línea). Oscurece a negro el texto claro
/// (`es_color_claro`, con su guarda de saturación: el amarillo o
/// verde vivo se conserva, como en el post-pase de siempre) cuyo
/// contraste contra ese fondo resultante es < 2:1. Devuelve true si
/// cambió alguna corrida.
pub(crate) fn oscurecer_corridas_sobre_fondo_resultante(
    corridas: &mut [Corrida],
    fondo: Option<(u8, u8, u8)>,
) -> bool {
    let fondo = fondo.unwrap_or((255, 255, 255));
    let mut cambio = false;
    for c in corridas.iter_mut() {
        if let Some(color) = c.color {
            if es_color_claro(color)
                && !resaltado_oscuro(&c.resaltado)
                && contraste(luminancia_relativa(color), luminancia_relativa(fondo)) < 2.0
            {
                c.color = None;
                cambio = true;
            }
        }
    }
    cambio
}

/// Post-pase de texto claro sin fondo (v0.21): recorre los bloques de
/// una página y oscurece el texto claro de cada párrafo, celda o
/// cuadro de texto que no lleve fondo. El texto claro CON fondo
/// (leyendas blancas sobre azul, títulos sobre banda) no se toca: ahí
/// el fondo es real y el blanco se lee. El texto claro SIN fondo es
/// texto cuyo fondo se perdió (rectángulo descartado, imagen de fondo
/// no recuperada): sin este pase quedaría invisible sobre blanco.
/// (v0.46, WF) `tarjetas`: cajas (x0, y0, x1, y1) de las tarjetas de
/// la página (degradado o rectángulo sólido) y de sus fondos de
/// color: un párrafo que cae sobre una tarjeta o sobre un fondo
/// conserva su color claro — la tarjeta o el fondo es su fondo en la
/// salida, aunque el párrafo no lleve sombreado (el sombreado
/// pintaría una banda de ancho completo y la tarjeta es una forma
/// en su caja medida). La prueba es por solape en y: en una página
/// posicional un texto claro a la altura de una tarjeta vive sobre
/// ella (o sobre una foto); un texto claro sobre blanco es invisible
/// en el propio PDF. Devuelve cuántos párrafos, celdas o cuadros se
/// oscurecieron.
pub(crate) fn oscurecer_texto_claro_sin_fondo(
    bloques: &mut [(Bloque, f32)],
    tarjetas: &[(f32, f32, f32, f32)],
) -> usize {
    let mut total = 0usize;
    for (b, y) in bloques.iter_mut() {
        // ¿Cae este bloque sobre una tarjeta o un fondo?
        let sobre_tarjeta = match b {
            Bloque::Parrafo { fin, .. } => tarjetas.iter().any(|(_, ty0, _, ty1)| {
                *y < *ty1 && fin.0 > *ty0
            }),
            _ => tarjetas.iter().any(|(_, ty0, _, ty1)| *y >= *ty0 && *y <= *ty1),
        };
        if sobre_tarjeta {
            continue;
        }
        match b {
            Bloque::Parrafo {
                corridas, sombreado, ..
            } => {
                if sombreado.is_none() && oscurecer_corridas_claras(corridas) {
                    total += 1;
                }
            }
            Bloque::Tabla {
                encabezado,
                filas,
                titulo,
                ..
            } => {
                let mut celdas: Vec<&mut Celda> = Vec::new();
                if let Some(enc) = encabezado.as_mut() {
                    celdas.extend(enc.iter_mut());
                }
                if let Some(tit) = titulo.as_mut() {
                    celdas.extend(tit.iter_mut());
                }
                for fila in filas.iter_mut() {
                    celdas.extend(fila.iter_mut());
                }
                for celda in celdas {
                    // (v0.47, WB-3) Una celda de pie conserva su texto
                    // claro: su fondo es la forma WA-1 recortada a su
                    // tramo (ver WB-1), no un sombreado de celda; sin
                    // esta excepción el post-pase la oscurecía a negro
                    // y el pie blanco quedaba negro sobre su banda azul
                    // (tabla estelar del Cosmos, Fig 23.5).
                    if celda.sombreado.is_none() && !celda.es_pie {
                        let mut oscurecida = false;
                        for linea in celda.lineas.iter_mut() {
                            if oscurecer_corridas_claras(linea) {
                                oscurecida = true;
                            }
                        }
                        if oscurecida {
                            total += 1;
                        }
                    }
                }
            }
            Bloque::CuadroTexto {
                parrafos,
                relleno,
                sobre_foto,
                ..
            } => {
                // (v0.43, punto 7) Un cuadro sobre una foto lleva su
                // fondo en la foto: su texto claro no se oscurece (un
                // rótulo blanco sobre foto oscura se leería en blanco;
                // oscurecido a negro sería invisible). Sin foto, el
                // cuadro está sobre la página blanca y el texto claro
                // sin fondo sí se oscurece, como un párrafo.
                // (v0.48, W4-2) Un cuadro CON relleno cuyo texto es
                // del color de su propio relleno es invisible en el
                // propio PDF (dorado sobre dorado): se oscurece solo
                // ese texto; el blanco sobre dorado se conserva.
                if let Some(fondo) = relleno {
                    for p in parrafos.iter_mut() {
                        if oscurecer_corridas_cercanas_a_fondo(&mut p.corridas, *fondo) {
                            total += 1;
                        }
                    }
                } else if !*sobre_foto {
                    for p in parrafos.iter_mut() {
                        if oscurecer_corridas_claras(&mut p.corridas) {
                            total += 1;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    total
}

/// ¿Es un guion de palabra partida al final del renglón? (v0.16):/// el texto anterior termina en '-' (o guion U+2010 / guion blando
/// U+00AD) precedido por una letra, y el siguiente empieza por una
/// letra minúscula: es la misma palabra partida por el ajuste de
/// línea ("bottle-" + "necks" = "bottlenecks"). Si el siguiente
/// empieza por mayúscula, dígito o signo, NO se une (compuesto,
/// rango o raya: "Madrid-" + "Barcelona" no es una palabra partida,
/// y un guion entre dos palabras ("bien-" + "estar") tampoco es
/// partida). Un guion en medio de la línea no se toca nunca: solo
/// el del final del renglón.
pub(crate) fn guion_final_partido(fin_previo: &str, inicio_siguiente: &str) -> bool {
    let ultimo = fin_previo.chars().last();
    let guion = matches!(ultimo, Some('-') | Some('\u{2010}') | Some('\u{00AD}'));
    if !guion {
        return false;
    }
    let previo = fin_previo.chars().rev().nth(1);
    if !previo.map_or(false, |c| c.is_alphabetic()) {
        return false;
    }
    inicio_siguiente
        .chars()
        .find(|c| !c.is_whitespace())
        .map_or(false, |c| c.is_lowercase())
}

// ---- movido desde src/reconstruccion.rs (v0.41, punto 5) ----
/// Sangría derecha de un párrafo de una sola línea (v0.18): la
/// sangría en puntos si va alineado al borde derecho de una imagen de
/// la página, o None si va a la izquierda. La comprobación es en
/// coordenadas del PDF: no centrado, más estrecho que la mitad de la
/// página, borde derecho a ≤ 4 pt del borde derecho de una imagen de
/// contenido que termina por encima de su base (p. ej. el autor bajo
/// la foto de portada, alineado al borde derecho de la foto). La
/// sangría se calcula con la geometría del .docx: el borde derecho de
/// la imagen tal como se renderiza dentro del área de texto (centrada,
/// a la izquierda o a la derecha), con su ancho topado al área de
/// texto igual que hace el escritor. `margenes` es (arriba, derecha,
/// abajo, izquierda) del documento; `bordes_imagen` son los
/// rectángulos (x0, x1, y0, y1) de las imágenes de contenido.
pub(crate) fn sangria_derecha(
    x0: f32,
    x1: f32,
    y_base: f32,
    ancho_pagina: f32,
    margenes: (f32, f32, f32, f32),
    bordes_imagen: &[(f32, f32, f32, f32)],
) -> Option<f32> {
    let centro_pagina = ancho_pagina / 2.0;
    if centro_pagina <= 0.0 || x1 <= x0 {
        return None;
    }
    // Centrado: su centro está sobre el centro de la página.
    if ((x0 + x1) / 2.0 - centro_pagina).abs() <= 8.0 {
        return None;
    }
    // Más estrecho que la mitad de la página.
    if x1 - x0 >= centro_pagina {
        return None;
    }
    let ancho_texto = (ancho_pagina - margenes.3 - margenes.1).max(100.0);
    for (ix0, ix1, _, iy1) in bordes_imagen {
        if (x1 - ix1).abs() > 4.0 || *iy1 > y_base + 0.5 {
            continue;
        }
        // Borde derecho de la imagen tal como se renderiza en el .docx.
        let ancho_img = (ix1 - ix0).min(ancho_texto);
        let borde_img = match alineacion_imagen(*ix0, *ix1, ancho_pagina) {
            crate::modelo::Alineacion::Centro => (ancho_texto + ancho_img) / 2.0,
            crate::modelo::Alineacion::Derecha => ancho_texto,
            _ => ancho_img,
        };
        let sangria = ancho_texto - borde_img;
        return Some(if sangria < 0.5 { 0.0 } else { sangria });
    }
    // (v0.35) Alineación a la derecha por el borde del área de texto:
    // una sola línea corta que termina a ≤12 pt del borde derecho del
    // área de texto y empieza bien a la derecha de su borde izquierdo
    // (las firmas al final de un prólogo: "ANTXÓN ALBERDI" termina a
    // 2.4 pt del borde derecho; «PADRÓN ACTUALIZADO» del padrón a
    // 8.1 pt) va alineada a la derecha, con sangría = borde derecho
    // del área - x1. La triple condición excluye el cuerpo: una línea
    // justificada es más ancha que la mitad del área y la última
    // línea de un párrafo empieza en el borde izquierdo. (Las firmas
    // de la pág. 13 del Cosmos salían a la izquierda.)
    let borde_der_texto = margenes.3 + ancho_texto;
    if (borde_der_texto - x1).abs() <= 12.0
        && x1 - x0 < 0.5 * ancho_texto
        && x0 - margenes.3 >= 60.0
    {
        let sangria = (borde_der_texto - x1).max(0.0);
        return Some(if sangria < 0.5 { 0.0 } else { sangria });
    }
    None
}

/// ¿Empieza esta línea un pie de figura o de tabla ("Figura N.",
/// "Tabla N.", "Gráfico N.", ...)? Misma lista de prefijos que
/// `es_pie_figura` (v0.37), pero a nivel de línea: el modal del
/// cuerpo no debe contar los pies (ver `tamano_cuerpo_pagina`).
/// Solo vale una línea PURA de pie (todos sus fragmentos al mismo
/// tamaño): en una página a dos columnas, el renglón de un pie y el
/// del cuerpo de la otra columna se mezclan en una sola línea (el
/// pie a 7.2 pt y el cuerpo a 10.29 pt); excluir esa línea mezclada
/// quitaría caracteres de cuerpo y falsearía el modal (Cosmos
/// p. 71: el texto de Febe subía a Heading 1).
pub(crate) fn es_inicio_pie_linea(l: &Linea) -> bool {
    let texto: String = l.fragmentos.iter().map(|f| f.texto.as_str()).collect();
    let t = texto.trim_start().to_lowercase();
    if !["figura ", "tabla ", "gráfico ", "grafico ", "figure ", "table "]
        .iter()
        .any(|p| t.starts_with(p))
    {
        return false;
    }
    let t_min = l
        .fragmentos
        .iter()
        .map(|f| f.tamano)
        .fold(f32::INFINITY, f32::min);
    let t_max = l
        .fragmentos
        .iter()
        .map(|f| f.tamano)
        .fold(0.0f32, f32::max);
    t_max - t_min <= 0.5
}

/// Tamaño del cuerpo de una página (v0.39): el tamaño de línea más
/// frecuente de la página (por renglón, no por fragmento), con
/// desempate hacia el tamaño menor (el cuerpo suele ser menor que
/// los títulos y más frecuente). Sirve para distinguir un título
/// real de una línea de cuerpo por tamaño RELATIVO, no absoluto:
/// el cuerpo de una diapositiva mide 20–32 pt y con el umbral
/// absoluto de antes (≥16 pt → H1) salía entero como Heading 1 en
/// negrita de 18 pt (evolución: 66 de 81 párrafos). 0.0 si no hay
/// líneas.
///
/// `excluir_pies`: en una PÁGINA, los pies de figura y de tabla no
/// son cuerpo y no entran en el histograma (ver abajo); en un CUADRO
/// de texto, el pie sí es el cuerpo del cuadro (el panel de la p. 69
/// del Cosmos solo trae su título y su pie, y el pie a 7.2 pt es el
/// que hace H1 al título a 11.3 pt) y se mide con todas las líneas.
pub(crate) fn tamano_cuerpo_pagina(lineas: &[Linea], excluir_pies: bool) -> f32 {
    // (v0.40, corrección) El cuerpo se mide por CARACTERES, no por
    // líneas: las etiquetas de una figura (muchas líneas cortas y
    // pequeñas) no deben pesar más que el cuerpo (pocas líneas
    // largas). En la p. 138 del Cosmos, 8 líneas de etiquetas a
    // 6 pt pesaban más que las 7 líneas de cuerpo a 10 pt y el
    // cuerpo salía Heading 1; en el cuadro de la p. 199, dos líneas
    // de anotación a 5.1 pt empataban con las dos del pie a 7.2 pt
    // y el desempate al menor dejaba el modal en 5 pt, con lo que
    // el pie salía Heading 1. Por caracteres, el cuerpo gana en
    // ambos casos. En empate, el menor (el cuerpo), como antes.
    //
    // (v0.41) Los pies de figura y de tabla NO son cuerpo y no
    // entran en el histograma de la PÁGINA: un pie largo (varias
    // líneas a 7.2 pt con más caracteres en total que el cuerpo a
    // 10.29 pt) se llevaba el modal y el cuerpo subía a Heading 1
    // (Cosmos pp. 90–91: «o pasan directamente de sólido a gas…»,
    // «este sentido, Plutón es muy parecido a» y «La lucha que libró
    // Clyde Tombaugh…» salían H1). Se excluye la línea que empieza
    // el pie y sus continuaciones: mismo tamaño (±0.5 pt), solape
    // en x (misma columna) y hueco de renglón (≤1.6× el tamaño) o
    // con un renglón de otro tamaño entre medias (dos columnas
    // mezcladas en la misma base: el pie sigue tras él, ≤4.5×).
    // Si al excluir no queda ningún carácter (un cuadro con solo
    // su pie), se mide con todas las líneas, como antes. En un
    // cuadro (`excluir_pies` false) no se excluye nada: el pie es
    // el cuerpo del cuadro (ver la doc de la función).
    let mut excluidas = vec![false; lineas.len()];
    if excluir_pies {
        let mut idx: Vec<usize> = (0..lineas.len()).collect();
        idx.sort_by(|a, b| {
            lineas[*a]
                .y
                .partial_cmp(&lineas[*b].y)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        // Pies abiertos: (tamaño, x0, x1, y de su última línea).
        let mut abiertos: Vec<(f32, f32, f32, f32)> = Vec::new();
        let mut tam_previo: Option<f32> = None;
        for &i in &idx {
            let l = &lineas[i];
            let x0 = l
                .fragmentos
                .iter()
                .map(|f| f.x)
                .fold(f32::INFINITY, f32::min);
            let x1 = l
                .fragmentos
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max);
            if es_inicio_pie_linea(l) {
                excluidas[i] = true;
                abiertos.push((l.tamano, x0, x1, l.y));
                tam_previo = Some(l.tamano);
                continue;
            }
            let mut es_cont = false;
            for b in abiertos.iter_mut() {
                let hueco = l.y - b.3;
                if hueco <= 0.0
                    || (l.tamano - b.0).abs() > 0.5
                    || x0 >= b.2 - 1.0
                    || b.1 >= x1 - 1.0
                {
                    continue;
                }
                let directo = hueco <= 1.6 * b.0;
                let tras_otro = hueco <= 4.5 * b.0
                    && tam_previo.map_or(false, |t| (t - b.0).abs() > 0.5);
                if directo || tras_otro {
                    es_cont = true;
                    b.3 = l.y;
                    break;
                }
            }
            // Poda: un pie cuya última línea quedó más de 4.5× su
            // tamaño por encima ya no continúa (lo que sigue es otro
            // párrafo, aunque tenga su mismo tamaño).
            abiertos.retain(|b| l.y - b.3 <= 4.5 * b.0);
            if es_cont {
                excluidas[i] = true;
            }
            tam_previo = Some(l.tamano);
        }
        // (v0.41) Un pie solo se excluye si el lote trae texto mayor
        // que él: si el pie es lo más grande del lote (una región de
        // figura con solo su pie y unas etiquetas pequeñas), excluirlo
        // dejaría el modal en el tamaño de las etiquetas y el propio
        // pie subiría a título (arXiv 2404.15506v4, Figura 6 a 9.97
        // pt sobre etiquetas a 7 pt: salía Heading 1). El pie es el
        // cuerpo de ese lote y no se toca.
        let tam_max_resto = lineas
            .iter()
            .enumerate()
            .filter(|(k, _)| !excluidas[*k])
            .map(|(_, l)| l.tamano)
            .fold(0.0f32, f32::max);
        if tam_max_resto > 0.0 {
            for (k, l) in lineas.iter().enumerate() {
                if excluidas[k] && l.tamano >= tam_max_resto {
                    excluidas[k] = false;
                }
            }
        }
    }
    let histograma = |excluidas: &[bool]| -> Vec<(i32, usize)> {
        let mut conteo: Vec<(i32, usize)> = Vec::new();
        for (k, l) in lineas.iter().enumerate() {
            if excluidas.get(k).copied().unwrap_or(false) {
                continue;
            }
            let t = l.tamano.round() as i32;
            if t <= 0 {
                continue;
            }
            let n = l
                .fragmentos
                .iter()
                .map(|f| f.texto.chars().filter(|c| !c.is_whitespace()).count())
                .sum::<usize>();
            if let Some(e) = conteo.iter_mut().find(|(v, _)| *v == t) {
                e.1 += n;
            } else {
                conteo.push((t, n));
            }
        }
        // Más frecuente; en empate, el menor (el cuerpo).
        conteo.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        conteo
    };
    let mut conteo = histograma(&excluidas);
    if conteo.iter().map(|(_, n)| n).sum::<usize>() == 0 {
        conteo = histograma(&vec![false; lineas.len()]);
    }
    conteo.first().map(|(t, _)| *t as f32).unwrap_or(0.0)
}

/// Nivel de título por tamaño relativo al cuerpo (v0.39): H1 si el
/// tamaño es ≥1.4× el cuerpo de la página, H2 si es ≥1.2×. Sin cuerpo
/// medido (0.0) se conservan los umbrales absolutos de antes (≥16 pt
/// → H1, ≥13 pt → H2). Un título de diapositiva a 44 pt sobre cuerpo
/// de 32 pt es H2 (1.375×); sobre cuerpo de 24 pt es H1 (1.83×);
/// un título de capítulo a 28 pt sobre cuerpo de 10 pt es H1.
pub(crate) fn nivel_titulo_por_tamano(tam: f32, tam_cuerpo: f32) -> Option<Estilo> {
    if tam_cuerpo > 0.0 {
        if tam >= tam_cuerpo * 1.4 {
            Some(Estilo::Titulo1)
        } else if tam >= tam_cuerpo * 1.2 {
            Some(Estilo::Titulo2)
        } else {
            None
        }
    } else if tam >= 16.0 {
        Some(Estilo::Titulo1)
    } else if tam >= 13.0 {
        Some(Estilo::Titulo2)
    } else {
        None
    }
}

/// (v0.93, R144) Evidencia de justificado medida en los bordes,
/// decidida ANTES que el centrado. Qué pasa: un párrafo justificado
/// sin última línea corta (todas las líneas llenan el ancho) salía
/// centrado. Por qué: cada línea llena tiene su centro sobre el
/// centro del área, así que el centrado se decidía primero y el
/// justificado (R120) exigía además «no centrado» y una última
/// línea corta (≥20 pt) con ≥4 líneas. La señal real de la
/// justificación no es la última línea: son los bordes alineados
/// entre líneas (izquierdo de la continuación y derecho de las
/// líneas que no son la última) y, cuando se puede medir, el
/// estiramiento de los espacios entre palabras. Regla:
/// - La evidencia se cuenta en líneas LLENAS alineadas: ≥3 líneas
///   llenas (la última también llena o casi) o el caso clásico de
///   R120 (≥4 líneas con última corta, ≥3 en referencia) es
///   justificado. Con última corta y solo 2 líneas llenas la
///   coincidencia de borde derecho puede ser azar de un texto a la
///   izquierda: no basta, como ya pedía R120.
/// - 2 líneas: además la última debe terminar en el borde derecho
///   común y haber estiramiento medido o llenado del área (con dos
///   líneas el borde derecho «común» de la primera es trivial y un
///   par a la izquierda puede coincidir por azar).
/// - Guarda de verso: líneas del mismo ancho con márgenes reales
///   simétricos a ambos lados del área y sin estiramiento medido
///   son un bloque centrado, no justificado; el centrado real es
///   el de márgenes simétricos. Si hay estiramiento, manda el
///   justificado aunque la columna vaya centrada en la página.
/// El tamaño se acota al cuerpo (≤13 pt, o el cuerpo medido de la
/// página): un título grande de líneas llenas no es cuerpo
/// justificado.
fn evidencia_justificado(
    lineas: &[Linea],
    tam_max: f32,
    tam_cuerpo_pagina: f32,
    es_referencia: bool,
    area_izq: f32,
    area_der: f32,
) -> bool {
    if lineas.len() < 2
        || !(tam_max <= 13.0
            || (tam_cuerpo_pagina > 0.0 && tam_max <= tam_cuerpo_pagina + 0.5))
    {
        return false;
    }
    let x0_linea = |l: &Linea| {
        l.fragmentos.iter().map(|f| f.x).fold(f32::INFINITY, f32::min)
    };
    let x1_linea = |l: &Linea| {
        l.fragmentos.iter().map(|f| f.x + f.ancho).fold(0.0f32, f32::max)
    };
    let x0s: Vec<f32> = lineas.iter().map(x0_linea).collect();
    let x1s: Vec<f32> = lineas.iter().map(x1_linea).collect();
    if x0s.iter().any(|x| !x.is_finite()) {
        return false;
    }
    // Borde izquierdo: la continuación comparte x0 (≤2,5 pt); la
    // primera puede llevar sangría de primera línea o colgante de
    // referencia (≤25 pt a un lado u otro, como en R120).
    let cont = &x0s[1..];
    let x0_min = cont.iter().copied().fold(f32::INFINITY, f32::min);
    let x0_max = cont.iter().copied().fold(0.0f32, f32::max);
    if x0_max - x0_min > 2.5 || (x0s[0] - x0_min).abs() > 25.0 {
        return false;
    }
    // Borde derecho: las líneas que no son la última comparten x1
    // (≤2 pt). La última puede acabar corta, alineada o casi: eso
    // ya no decide.
    let no_ult = &x1s[..x1s.len() - 1];
    let x1_min = no_ult.iter().copied().fold(f32::INFINITY, f32::min);
    let x1_max = no_ult.iter().copied().fold(0.0f32, f32::max);
    let ancho = x1_max - x0_min;
    if x1_max - x1_min > 2.0 || ancho <= 140.0 {
        return false;
    }
    // Estiramiento de espacios: huecos entre fragmentos vecinos de
    // la misma línea en rango de espacio de palabra (0,5 pt a
    // 3×tamaño; más es columna o tabulación). El espacio natural
    // ronda 0,25–0,33 em; mediana >0,40 em es espacio estirado
    // por la justificación. Solo evidencia positiva: si la línea
    // viene en un solo fragmento no hay hueco que medir.
    let mut huecos: Vec<f32> = Vec::new();
    for l in lineas {
        let mut frags: Vec<&crate::pdf_entrada::Fragmento> =
            l.fragmentos.iter().collect();
        frags.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
        for par in frags.windows(2) {
            let hueco = par[1].x - (par[0].x + par[0].ancho);
            if hueco > 0.5 && hueco < 3.0 * tam_max.max(1.0) {
                huecos.push(hueco);
            }
        }
    }
    huecos.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let estiramiento = huecos.len() >= 4
        && huecos[huecos.len() / 2] > 0.40 * tam_max.max(1.0);
    // Márgenes simétricos reales: el bloque deja holgura parecida
    // (>8 pt) a ambos lados del área. Sin estiramiento medido eso
    // es un bloque centrado (verso de igual ancho), no justificado.
    let x1_bloque = x1s.iter().copied().fold(0.0f32, f32::max);
    let holgura_izq = x0_min.min(x0s[0]) - area_izq;
    let holgura_der = area_der - x1_bloque;
    let simetricos_reales = holgura_izq > 8.0
        && holgura_der > 8.0
        && (holgura_izq - holgura_der).abs() <= 3.0;
    if simetricos_reales && !estiramiento {
        // Excepción clásica: última línea corta pegada al borde
        // izquierdo común (su x0 es el del bloque, no el simétrico
        // de una línea corta centrada).
        let ultima_corta_izquierda = x1_max - x1s[x1s.len() - 1] >= 20.0
            && (x0s[x0s.len() - 1] - x0_min).abs() <= 2.5;
        if !ultima_corta_izquierda {
            return false;
        }
    }
    // Última corta: solo vale el caso clásico (≥4 líneas, ≥3 en
    // referencia); sin última corta, 3 líneas llenas alineadas ya
    // son evidencia suficiente y no se exige la corta.
    if x1_max - x1s[x1s.len() - 1] >= 20.0 {
        return lineas.len() >= 4 || (es_referencia && lineas.len() >= 3);
    }
    if lineas.len() >= 3 {
        return true;
    }
    // Dos líneas: la última también termina en el borde derecho y
    // hay estiramiento o el bloque llena el área de lado a lado.
    let ultima_alineada = (x1s[1] - x1s[0]).abs() <= 2.0;
    let llena_area = holgura_izq <= 3.0 && holgura_der <= 3.0;
    ultima_alineada && (estiramiento || llena_area)
}

pub(crate) fn parrafo_de_lineas(
    lineas: &[Linea],
    lista: Option<Lista>,
    centro_pagina: f32,
    degradados: &[crate::pdf_entrada::Degradado],
    // Rectángulos sólidos de la página (v0.21): un párrafo cuyo
    // texto va sobre un rectángulo de color (título blanco sobre
    // banda azul) lleva ese color como sombreado. &[] = no hay
    // rellenos (texto girado, cajas de texto).
    rellenos: &[crate::pdf_entrada::Relleno],
    // Rectángulos de las imágenes de la página (v0.18): (x0, x1,
    // y0, y1) para detectar párrafos alineados al borde derecho de
    // una imagen. &[] = no hay imágenes.
    bordes_imagen: &[(f32, f32, f32, f32)],
    // Márgenes del documento (arriba, derecha, abajo, izquierda):
    // el área de texto para calcular la sangría derecha.
    margenes: (f32, f32, f32, f32),
    config: &Config,
    // Tamaño del cuerpo de la página (v0.39, ver
    // tamano_cuerpo_pagina): el umbral de título es relativo a él.
    // 0.0 = no medido (umbrales absolutos de antes).
    tam_cuerpo_pagina: f32,
) -> Bloque {
    let mut corridas: Vec<Corrida> = Vec::new();
    for (k, linea) in lineas.iter().enumerate() {
        if k > 0 {
            // Palabra partida por guión al final del renglón (v0.16):
            // si la línea anterior termina en '-' y la siguiente
            // empieza por minúscula, es la misma palabra: se quita el
            // guion y se pega sin espacio, en vez del espacio habitual.
            let fin_previo = corridas
                .iter()
                .rev()
                .find(|c| !c.texto.is_empty())
                .map(|c| c.texto.as_str())
                .unwrap_or("");
            let corridas_sig = linea.corridas(config);
            let inicio_siguiente = corridas_sig
                .iter()
                .find(|c| !c.texto.is_empty())
                .map(|c| c.texto.as_str())
                .unwrap_or("");
            if guion_final_partido(fin_previo, inicio_siguiente) {
                if let Some(ult) = corridas.iter_mut().rev().find(|c| !c.texto.is_empty()) {
                    ult.texto.pop();
                }
            } else if let Some(ult) = corridas.last_mut() {
                // Une las líneas del párrafo con un espacio.
                if !ult.texto.ends_with(' ') && ult.nota_pie.is_none() {
                    ult.texto.push(' ');
                }
            }
        }
        for c in linea.corridas(config) {
            corridas.push(c);
        }
    }
    let tam_max = lineas.iter().map(|l| l.tamano).fold(0.0f32, f32::max);
    // Rol de estructura (v0.14): si algún fragmento del párrafo trae
    // rol de título (H1/H2/H3/Title), ese es su nivel, aunque el tamaño
    // no llegue al umbral (un H1 de 13 pt en un PDF etiquetado es un
    // título, no cuerpo). Los roles H1/H2/H3 y Title promocionan.
    // (v0.41) Un rol de cuerpo (P) sí limita: si todos los fragmentos
    // con rol de bloque son párrafos, el párrafo es cuerpo aunque sea
    // grande (un P a ≥1.4× el modal no es un título). Solo dos
    // excepciones, ambas con forma de título: un párrafo CORTO (1–2
    // líneas, ≤10 palabras) y un párrafo TODO EN NEGRITA. Los
    // productores etiquetan títulos como P (en evolución, "FACTORES
    // QUE AFECTAN..." y «ÓRGANO ANÁLOGO», que viene como P aunque su
    // gemelo «ÓRGANO HOMÓLOGO» es H1 a 36 pt; en arXiv 2501.05722v1
    // el título del artículo viene como P a 14 pt en negrita, y en
    // UMURF los títulos de artículo vienen como P a 18 pt en
    // negrita) y ahí manda el tamaño, como antes. Sin rol, manda el
    // tamaño, como siempre. (Un rol Otro —contenedor sin rol de
    // bloque, como el /Part del Cosmos— no es rol de bloque y no
    // cuenta.)
    let rol_titulo = lineas
        .iter()
        .flat_map(|l| l.fragmentos.iter())
        .filter_map(|f| f.rol_estructura)
        .find(|r| {
            matches!(
                r,
                crate::estructura::RolEstructura::H1
                    | crate::estructura::RolEstructura::H2
                    | crate::estructura::RolEstructura::H3
                    | crate::estructura::RolEstructura::Titulo
            )
        });
    // Roles de bloque presentes en el párrafo (sin Otro).
    let roles_bloque: Vec<crate::estructura::RolEstructura> = lineas
        .iter()
        .flat_map(|l| l.fragmentos.iter())
        .filter_map(|f| f.rol_estructura)
        .filter(|r| !matches!(r, crate::estructura::RolEstructura::Otro))
        .collect();
    let todos_parrafo = !roles_bloque.is_empty()
        && roles_bloque
            .iter()
            .all(|r| matches!(r, crate::estructura::RolEstructura::Parrafo));
    // Palabras del párrafo, forma corta de título (1–2 líneas,
    // ≤10 palabras) y todo en negrita: ver el comentario del rol P,
    // arriba.
    let palabras_parrafo = lineas
        .iter()
        .flat_map(|l| l.fragmentos.iter().map(|f| f.texto.as_str()))
        .collect::<String>()
        .split_whitespace()
        .count();
    let titulo_corto =
        lineas.len() <= 2 && palabras_parrafo <= 10 && palabras_parrafo > 0;
    let todo_negrita = !corridas.is_empty()
        && corridas
            .iter()
            .filter(|c| !c.texto.trim().is_empty())
            .all(|c| c.negrita);
    // (v0.39) Título por negrita a igual tamaño: una o dos líneas,
    // todas en negrita, cortas (≤10 palabras) y a tamaño de cuerpo
    // son un título menor (H2), no cuerpo: el título de la
    // diapositiva 3 de evolución («FACTORES QUE AFECTAN EL PROCESO
    // DE EVOLUCIÓN», 28 pt en negrita sobre cuerpo de 28 pt) no se
    // distingue por tamaño, solo por negrita, y un título de dos
    // líneas («¿Hasta cuándo el planeta del astrónomo?», Cosmos
    // p. 91) tampoco. No es lista (los ítems con marcador quedan
    // fuera) ni párrafo de varias líneas (la primera línea en
    // negrita de un párrafo de cuerpo no es un título: aquí TODAS
    // las líneas van en negrita).
    let titulo_por_negrita: Option<Estilo> = {
        let texto: String = lineas
            .iter()
            .flat_map(|l| l.fragmentos.iter().map(|f| f.texto.as_str()))
            .collect();
        let palabras = texto.split_whitespace().count();
        // (v0.60, R10) Título numerado como ítem de lista: el
        // marcador es puramente textual («1. ¿Qué es…?»), así que
        // un título de una sola línea, todo en negrita, corto y
        // ≥1,5 pt por encima del cuerpo sigue siendo título
        // (Heading) aunque conserve su numPr. Un ítem de cuerpo
        // (11 pt sobre cuerpo de 11) no cumple el +1,5 y no sube.
        let lista_titulo = lista.is_some()
            && lineas.len() == 1
            && todo_negrita
            && palabras <= 10
            && palabras > 0
            && tam_max >= tam_cuerpo_pagina + 1.5
            && tam_cuerpo_pagina > 0.0;
        if (lista.is_none() || lista_titulo)
            && lineas.len() <= 2
            && todo_negrita
            && palabras <= 10
            && palabras > 0
            // (v0.39) Tolerancia de 0.5 pt: el cuerpo modal se
            // redondea a enteros (28) pero el tamaño real del PDF
            // puede ser 27.96; sin esto la regla no disparaba.
            && tam_max + 0.5 >= tam_cuerpo_pagina
            && tam_cuerpo_pagina > 0.0
        {
            Some(Estilo::Titulo2)
        } else {
            None
        }
    };
    // (v0.42, punto 7) Forma de título para la promoción POR TAMAÑO:
    // un título es corto: 1–2 líneas o ≤10 palabras (la misma forma
    // que `titulo_corto` y que el título por negrita, solo que en
    // disyunción: un título largo envuelve en 3 líneas con pocas
    // palabras, y uno de pocas líneas puede llevar 11). Un párrafo
    // LARGO en ambas medidas (>2 líneas Y >10 palabras) es texto
    // corrido, no un título, por grande que parezca junto al modal
    // de su grupo: el Cosmos mezcla dos cuerpos (AGaramond 10.29 pt
    // y Frutiger 8.23 pt) y en un grupo dominado por el cuerpo
    // pequeño el cuerpo grande (10.29 = 1.29× el modal 8) subía a H2
    // en párrafos de 6–14 líneas y 25–73 palabras, sin negrita ni
    // rol. La promoción por rol no se toca (es estructura explícita)
    // y la de negrita tampoco (ya exige ≤2 líneas y ≤10 palabras).
    let forma_titulo = lineas.len() <= 2 || palabras_parrafo <= 10;
    // Nivel por tamaño con la guarda de forma: sin forma de título
    // no hay promoción por tamaño (el párrafo cae al título por
    // negrita, que tampoco dispara con >2 líneas, y de ahí a Normal).
    let nivel_tamano = if forma_titulo {
        nivel_titulo_por_tamano(tam_max, tam_cuerpo_pagina)
    } else {
        None
    };
    let (estilo, titulo_por_rol) = match rol_titulo {
        Some(crate::estructura::RolEstructura::H1)
        | Some(crate::estructura::RolEstructura::Titulo) => (Estilo::Titulo1, true),
        Some(crate::estructura::RolEstructura::H2) => (Estilo::Titulo2, true),
        Some(crate::estructura::RolEstructura::H3) => (Estilo::Titulo3, true),
        // Roles Table/Caption (v0.17): si todos los fragmentos con rol
        // son de tabla o pie de figura, el párrafo es cuerpo aunque
        // sea grande: el contenido de una tabla o un pie no es un
        // título (un pie en 16 pt no debe salir como Heading 1).
        _ if {
            let roles: Vec<crate::estructura::RolEstructura> = lineas
                .iter()
                .flat_map(|l| l.fragmentos.iter())
                .filter_map(|f| f.rol_estructura)
                .collect();
            !roles.is_empty()
                && roles.iter().all(|r| {
                    matches!(
                        r,
                        crate::estructura::RolEstructura::Tabla
                            | crate::estructura::RolEstructura::Caption
                    )
                })
        } => (Estilo::Normal, false),
        // (v0.41) Rol P como verdad (ver arriba): un párrafo de
        // cuerpo no sube a H1 por grande que sea; el H2 por tamaño
        // (1.2–1.4×) y el título por negrita se conservan. Un
        // párrafo corto con forma de título, o todo en negrita, no
        // se toca (título mal etiquetado como P).
        _ if todos_parrafo && !titulo_corto && !todo_negrita => match nivel_tamano {
            Some(Estilo::Titulo1) => (Estilo::Normal, false),
            Some(e) => (e, false),
            None => match titulo_por_negrita {
                Some(e) => (e, false),
                None => (Estilo::Normal, false),
            },
        },
        // (v0.39) Tamaño RELATIVO al cuerpo de la página (ver
        // nivel_titulo_por_tamano): el umbral absoluto de antes
        // convertía el cuerpo de una diapositiva (20–32 pt) entero
        // en Heading 1. Un título de capítulo a 28 pt sobre cuerpo
        // de 10 pt sigue siendo H1; un cuerpo a 32 pt sobre cuerpo
        // de 32 pt es Normal.
        _ => match nivel_tamano {
            Some(e) => (e, false),
            None => match titulo_por_negrita {
                Some(e) => (e, false),
                None => (Estilo::Normal, false),
            },
        },
    };
    // (v0.61, R18) Entrada de bibliografía: un párrafo que empieza
    // por «[n]» es una referencia, no cuerpo normal: lleva el estilo
    // Referencia (sangría francesa). No es título: una referencia
    // no sube a Heading aunque sea corta y en negrita.
    let estilo = if estilo == Estilo::Normal
        && !lineas.is_empty()
        && es_inicio_referencia(&lineas[0], config)
    {
        Estilo::Referencia
    } else {
        estilo
    };
    // Centrado: todas las líneas del párrafo van centradas sobre el
    // centro del ÁREA DE TEXTO (su centro a menos de 3 pt). Es ahí
    // donde Word/LO centra realmente un párrafo con jc=center sin
    // sangría, no en el centro de la página: con márgenes asimétricos
    // el centro del área no es el de la página (el padrón: área
    // [36.5, 770.6], centro 403.55; página 396) y juzgar contra la
    // página dejaba los roles del cierre («SECRETARIA DE...», centro
    // 390,55) como «centrados» cuando se renderizan a 403,75, 13 pt
    // a la derecha. Un párrafo justificado ya quedó decidido antes
    // (R144): sus líneas llenas tienen el centro sobre el del área
    // y sin esa guarda salían centradas.
    let centro_linea = |l: &Linea| -> (f32, f32) {
        let x0 = l.fragmentos.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
        let x1 = l
            .fragmentos
            .iter()
            .map(|f| f.x + f.ancho)
            .fold(0.0f32, f32::max);
        ((x0 + x1) / 2.0, x1 - x0)
    };
    // Geometría del área de texto (v0.45, WC): los márgenes son
    // (arriba, derecha, abajo, izquierda); el área va de margenes.3
    // a 2*centro_pagina - margenes.1.
    let area_izq = margenes.3;
    let area_der = centro_pagina * 2.0 - margenes.1;
    let area_centro = (area_izq + area_der) / 2.0;
    let area_ancho = (area_der - area_izq).max(1.0);
    // (v0.93, R144) El justificado se decide antes que el centrado:
    // una línea que llena el ancho tiene el centro sobre el centro
    // del área y parecía centrada; con bordes alineados entre
    // líneas es justificada, acabe o no en línea corta.
    let justificado = evidencia_justificado(
        lineas,
        tam_max,
        tam_cuerpo_pagina,
        estilo == Estilo::Referencia,
        area_izq,
        area_der,
    );
    let centrado_pagina = !justificado
        && centro_pagina > 0.0
        && !lineas.is_empty()
        && lineas
            .iter()
            .all(|l| (centro_linea(l).0 - area_centro).abs() <= 3.0);
    let centros: Vec<(f32, f32)> = lineas.iter().map(centro_linea).collect();
    let centro_medio = if centros.is_empty() {
        0.0
    } else {
        centros.iter().map(|c| c.0).sum::<f32>() / centros.len() as f32
    };
    let ancho_max = centros.iter().map(|c| c.1).fold(0.0f32, f32::max);
    // (v0.45, WC) Centrado sobre el CENTRO DEL ÁREA DE TEXTO: con
    // márgenes asimétricos el centro del área no es el de la página
    // (el padrón: área [36.5, 770.6], centro 403.55; página 396) y
    // los títulos («PADRÓN OFICIAL», «CIUDAD UNIVERSITARIA...») y
    // el tercer bloque de firmas salían a la izquierda sin jc.
    // Solo líneas cuyo centro medio está a ≤30 pt del centro del
    // área y cuyo texto cabe en el área estrechada por la sangría
    // que lo centra exactamente (ancho + 2×desplazamiento ≤ ancho
    // del área; antes se exigía ≤70% del área y las líneas anchas
    // como los roles del cierre, 666 pt, quedaban fuera) sin tocar
    // ningún margen (un renglón de cuerpo empieza en el margen y no
    // es un centrado): un párrafo de cuerpo justificado no cumple
    // (sus líneas llenan el área) y uno alineado a la izquierda
    // tampoco (su centro medio está lejos del centro del área). La
    // sangría en un solo lado deja el centro renderizado EXACTO (el
    // de la media de las líneas, no el del área). La línea sigue
    // siendo UNA sola línea: no se parte en bloques laterales.
    let mut centrado_area = false;
    let mut sangria_centro_izq: Option<f32> = None;
    let mut sangria_centro_der: Option<f32> = None;
    if !justificado && !centrado_pagina && centro_pagina > 0.0 && !lineas.is_empty() {
        let desplazamiento = (centro_medio - area_centro).abs();
        // (v0.46, R3) La línea ancha solo se centra por ajuste si no
        // toca ningún margen: un renglón de cuerpo empieza en el
        // margen izquierdo (holgura 0) y no es un centrado aunque su
        // centro quede a ≤30 pt y quepa estrechado; una línea centrada
        // de verdad deja holgura a ambos lados (los roles del cierre:
        // 21,1 pt a la izquierda y 47,5 a la derecha).
        let x0_min = centros
            .iter()
            .map(|c| c.0 - c.1 / 2.0)
            .fold(f32::INFINITY, f32::min);
        let x1_max = centros
            .iter()
            .map(|c| c.0 + c.1 / 2.0)
            .fold(0.0f32, f32::max);
        let sin_tocar_margenes =
            x0_min - area_izq > 5.0 && area_der - x1_max > 5.0;
        let cabe_estrechado = ancho_max + 2.0 * desplazamiento <= area_ancho
            && sin_tocar_margenes;
        if desplazamiento <= 30.0
            && (ancho_max <= 0.70 * area_ancho || cabe_estrechado)
        {
            centrado_area = true;
            if centro_medio > area_centro {
                sangria_centro_izq = Some(2.0 * (centro_medio - area_centro));
            } else if centro_medio < area_centro {
                sangria_centro_der = Some(2.0 * (area_centro - centro_medio));
            }
        }
    }
    // (v0.45, WC) Centrado en una MITAD del área: un bloque centrado
    // en la mitad izquierda o derecha (dos firmas lado a lado, cada
    // una centrada en su mitad). Solo si todas las líneas centran en
    // la mitad (≤8 pt) y son cortas (≤80% de la mitad); con más de
    // una línea, las x0 deben variar (>3 pt) para no centrar texto
    // justificado o alineado a la izquierda (sus líneas comparten
    // x0). La sangría estrecha la caja a la mitad, así que el centro
    // renderizado es el de la mitad.
    // (v0.61, R21) Un bloque centrado en una mitad es CORTO y no es
    // un ítem de lista: el cuerpo a dos columnas llena su columna y
    // su centro coincide con el de la mitad (la columna ES casi la
    // mitad), así que sin tope el cuerpo se centraba en la mitad y
    // la sangría (ancho de media página) era mayor que la columna:
    // «Page Diversity» salía con w:right="4950" y WordCraft la
    // dibujaba letra por letra en vertical. El tope era 92%: el
    // renglón del cuerpo (91,7% de la mitad) pasaba por 0,8 pt. Con
    // 80% el cuerpo queda fuera y la firma más ancha medida (70,1%
    // de la mitad, «LIC. MARÍA DE LOURDES ZEA ROSALES») sigue
    // dentro. Y un ítem de lista nunca es un bloque de firmas: su
    // sangría francesa hace variar las x0 y burlaba la guarda.
    let mut centrado_mitad: Option<(bool, f32, f32)> = None;
    if !justificado && !centrado_pagina && !centrado_area && centro_pagina > 0.0 && !lineas.is_empty() {
        let x0_min = lineas
            .iter()
            .flat_map(|l| l.fragmentos.iter().map(|f| f.x))
            .fold(f32::INFINITY, f32::min);
        let x0_max = lineas
            .iter()
            .flat_map(|l| l.fragmentos.iter().map(|f| f.x))
            .fold(0.0f32, f32::max);
        let x0_dispersion = x0_max - x0_min;
        for (mitad_centro, mitad_ancho, es_izq) in [
            (
                (area_izq + centro_pagina) / 2.0,
                centro_pagina - area_izq,
                true,
            ),
            (
                (centro_pagina + area_der) / 2.0,
                area_der - centro_pagina,
                false,
            ),
        ] {
            if mitad_ancho <= 0.0 {
                continue;
            }
            if centros.iter().all(|c| (c.0 - mitad_centro).abs() <= 8.0)
                && ancho_max <= 0.80 * mitad_ancho
                && lista.is_none()
                && (lineas.len() == 1 || x0_dispersion > 3.0)
            {
                // Izquierda: estrechar por la derecha hasta el centro
                // de la página; derecha: estrechar por la izquierda.
                let (izq, der) = if es_izq {
                    (None, Some(area_der - centro_pagina))
                } else {
                    (Some(centro_pagina - area_izq), None)
                };
                centrado_mitad = Some((es_izq, izq.unwrap_or(0.0), der.unwrap_or(0.0)));
                break;
            }
        }
    }
    // (v0.46, R3) Rescate del centrado plano: si el centrado exacto
    // no cabe (la línea es tan ancha que la sangría la partiría),
    // centrar sin sangría antes que dejarla a la izquierda: se
    // renderiza en el centro del área, a ≤8 pt del medido, en una
    // sola línea.
    let centrado_rescate = !justificado
        && !centrado_pagina
        && !centrado_area
        && centrado_mitad.is_none()
        && centro_pagina > 0.0
        && !lineas.is_empty()
        && (centro_medio - area_centro).abs() <= 8.0;
    // (v0.84, R119) Un ítem de lista nunca va centrado: su sangría
    // francesa desplaza el centro medio y el rescate lo centraba
    // (primer ítem del demo con jc=center y el número corrido).
    let centrado = lista.is_none()
        && !justificado
        && (centrado_pagina || centrado_area || centrado_mitad.is_some() || centrado_rescate);
    // Sangrías del centrado (área o mitad): estrechan la caja para
    // que el centro renderizado sea el medido.
    let (sangria_centro_izq, sangria_centro_der) = if centrado_area {
        (sangria_centro_izq, sangria_centro_der)
    } else if let Some((es_izq, izq, der)) = centrado_mitad {
        if es_izq {
            (None, Some(der))
        } else {
            (Some(izq), None)
        }
    } else {
        (None, None)
    };
    // Alineación a la derecha (v0.18): una sola línea, no de lista,
    // con el borde derecho sobre el de una imagen de la página (ver
    // `sangria_derecha`). El autor de la portada de evolución va así:
    // su borde derecho (837) coincide con el de la foto (839). Las
    // notas al pie sin referencia usan la misma regla en `reconstruir`.
    let sangria_derecha_pt = if !centrado && lista.is_none() && lineas.len() == 1 {
        let l = &lineas[0];
        let x0 = l
            .fragmentos
            .iter()
            .map(|f| f.x)
            .fold(f32::INFINITY, f32::min);
        let x1 = l
            .fragmentos
            .iter()
            .map(|f| f.x + f.ancho)
            .fold(0.0f32, f32::max);
        sangria_derecha(x0, x1, l.y, centro_pagina * 2.0, margenes, bordes_imagen)
    } else {
        None
    };
    // Sombreado del párrafo: el área del párrafo (de la primera base
    // menos el ascendente a la última base más el descendente). Primero
    // un relleno sólido del PDF que cubra al menos la mitad del área
    // (misma regla que en las celdas, v0.20: se toma el de mayor
    // solape y solo vale si el texto se lee sobre él — un título
    // blanco sobre banda azul sí, un texto negro junto a una figura
    // azul no). Sin relleno válido, un degradado de fondo aporta su
    // color dominante (sin prueba de contraste: es una aproximación,
    // como en las celdas). Sin fondo real no se inventa ninguno: el
    // texto claro sin fondo se oscurece en el post-pase (v0.21).
    let sombreado = {
        let x0 = lineas
            .iter()
            .flat_map(|l| l.fragmentos.iter().map(|f| f.x))
            .fold(f32::INFINITY, f32::min);
        let x1 = lineas
            .iter()
            .flat_map(|l| l.fragmentos.iter().map(|f| f.x + f.ancho))
            .fold(0.0f32, f32::max);
        let y0 = lineas.first().map(|l| l.y - l.tamano).unwrap_or(0.0);
        let y1 = lineas.last().map(|l| l.y + l.tamano * 0.3).unwrap_or(0.0);
        if !(x0.is_finite() && x1 > x0) {
            None
        } else {
            let area = (x1 - x0).max(1.0) * (y1 - y0).max(1.0);
            let mut mejor: Option<(f32, String)> = None;
            for r in rellenos {
                // (v0.42, punto 8) El fondo se mide con el
                // rectángulo como se pintó (rect_original), no con
                // la caja recortada por el CropBox: el recorte
                // mueve el borde superior de la banda al borde
                // visible y el texto que vive por encima de él
                // (el autor blanco de un capítulo, sobre la banda
                // azul) quedaba sin fondo: sin sombreado, el
                // post-pase de texto claro lo oscurecía a negro.
                // Con el rectángulo pintado, ese texto conserva su
                // fondo real y su color claro.
                let (rx0, ry0, rx1, ry1) =
                    crate::reconstruccion_tablas::rect_pintado_relleno(r);
                let ix0 = rx0.max(x0);
                let ix1 = rx1.min(x1);
                let iy0 = ry0.max(y0);
                let iy1 = ry1.min(y1);
                if ix1 <= ix0 || iy1 <= iy0 {
                    continue;
                }
                let solape = (ix1 - ix0) * (iy1 - iy0);
                if mejor.as_ref().map(|(m, _)| solape > *m).unwrap_or(true) {
                    mejor = Some((solape, r.hex()));
                }
            }
            // (v0.43, punto 6) Un fondo casi blanco (luminancia >0,8)
            // no se asigna como sombreado cuando el texto es oscuro:
            // el texto ya se lee sobre blanco, y el sombreado solo
            // tiñe el párrafo del color del panel que hay detrás de
            // la tarjeta blanca. El degradado se valida igual que el
            // relleno: antes no se contrastaba contra el texto.
            let (hay_texto, color_texto) =
                texto_y_color(std::slice::from_ref(&corridas));
            let mut sombreado = None;
            if let Some((solape, hex)) = mejor {
                if solape / area >= config.solape_figura
                    && fondo_valido_para_texto(&hex, color_texto, hay_texto)
                    && !es_fondo_casi_blanco(&hex, color_texto, hay_texto)
                {
                    sombreado = Some(hex);
                }
            }
            if sombreado.is_none() {
                if let Some(hex) =
                    sombreado_de_area(x0, y0, x1, y1, degradados, config)
                {
                    if fondo_valido_para_texto(&hex, color_texto, hay_texto)
                        && !es_fondo_casi_blanco(&hex, color_texto, hay_texto)
                    {
                        sombreado = Some(hex);
                    }
                }
            }
            sombreado
        }
    };
    // (v0.84, R120; v0.93, R144) El justificado ya se decidió
    // arriba, antes que el centrado, por bordes alineados y
    // estiramiento de espacios (`evidencia_justificado`), sin
    // exigir última línea corta. Aquí solo queda la sangría
    // francesa de la referencia: continuación − primera línea.
    let x0_linea = |l: &Linea| {
        l.fragmentos.iter().map(|f| f.x).fold(f32::INFINITY, f32::min)
    };
    let colgante_pt = if estilo == Estilo::Referencia && lineas.len() >= 2 {
        let mut cont: Vec<f32> = lineas[1..].iter().map(|l| x0_linea(l)).collect();
        cont.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let d = cont[cont.len() / 2] - x0_linea(&lineas[0]);
        if (6.0..=30.0).contains(&d) { d } else { 0.0 }
    } else {
        0.0
    };
    Bloque::Parrafo {
        corridas,
        estilo,
        lista,
        espacio_antes_pt: 0.0,
        espacio_despues_pt: -1.0,
        centrado,
        justificado,
        colgante_pt,
        // (v0.45, WC) Un párrafo centrado lleva la sangría del
        // centrado (área o mitad), no la de la derecha: su jc es
        // center y la sangría estrecha la caja al centro medido.
        sangria_derecha_pt: if centrado {
            sangria_centro_der
        } else {
            sangria_derecha_pt
        },
        alineacion_derecha: !centrado && sangria_derecha_pt.is_some(),
        sombreado,
        keep_next: false,
        titulo_por_rol,
        // Última baseline y su tamaño (v0.19): el post-pase de
        // huecos alrededor de imágenes mide desde aquí.
        fin: match lineas.last() {
            Some(l) => (l.y, l.tamano),
            None => (0.0, 0.0),
        },
        // (v0.31) Capitular de la primera línea del párrafo, si el
        // pre-pase de capitulares la marcó.
        capitular: lineas.first().and_then(|l| l.capitular),
        // (v0.45, WC) Sangría izquierda del centrado (área o mitad):
        // estrecha la caja para que el centro renderizado sea el
        // medido; en un párrafo no centrado no hay sangría izquierda.
        sangria_izquierda_pt: if centrado {
            sangria_centro_izq
        } else {
            None
        },
        // Paso de línea medido del PDF (v0.35): mediana de los
        // huecos entre baselines consecutivas, acotada a
        // [tamaño, 2.5 × tamaño] (un hueco mayor es espaciado, no
        // interlineado; uno menor solaparía los glifos).
        paso_linea_pt: {
            let mut huecos: Vec<f32> = lineas
                .windows(2)
                .map(|w| w[1].y - w[0].y)
                .filter(|h| *h > 0.0)
                .collect();
            huecos.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let tam_max = lineas.iter().map(|l| l.tamano).fold(0.0f32, f32::max);
            match huecos.len() {
                0 => 0.0,
                n => huecos[n / 2].clamp(tam_max.max(6.0), config.paso_linea_max_factor * tam_max.max(6.0)),
            }
        },
        // Borde inferior (v0.37): false aquí; lo marca el post-pase
        // marcar_bordes_titulo al final de reconstruir_pagina.
        borde_inferior: None,
        // (v0.49, W3) Línea exacta de panel: false aquí; solo la
        // fija ajustar_pagina_panel por recurrencia.
        linea_exacta_panel: false,
    }
}

/// Divide una línea en sub-líneas por línea base fina (tolerancia 0.5 pt).
/// Dos fragmentos a 0.5 pt de distancia no comparten renglón: suele ser
/// el texto de una celda fusionada verticalmente (centrado) frente al
/// renglón siguiente de la tabla.
pub(crate) fn sublineas_de_linea(linea: &Linea, config: &Config) -> Vec<Linea> {
    let mut frags = linea.fragmentos.clone();
    frags.sort_by(|a, b| {
        a.y.partial_cmp(&b.y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut grupos: Vec<Vec<Fragmento>> = Vec::new();
    for frag in frags {
        // Tolerancia estricta (`Config::tolerancia_base_pt`): dos líneas
        // base a 0.5 pt son dos renglones distintos (p. ej. texto de
        // celda fusionada centrado).
        match grupos.last_mut() {
            Some(g) if (frag.y - g[0].y).abs() <= config.tolerancia_base_pt => g.push(frag),
            _ => grupos.push(vec![frag]),
        }
    }
    // (v0.46) Un grupo de solo fragmentos desplazados (superíndice/
    // subíndice, con su desplazamiento ya marcado por
    // `marcar_desplazados_en_linea` o por Ts) no es un renglón
    // propio: se funde en el renglón base vecino, con el mismo
    // criterio del pase de fusión de `agrupar_lineas` (más estrecho
    // que la base, cerca en horizontal). Sin esto, el sufijo de un
    // ordinal ("er" de "1er", elevado 1-3 pt sin Ts) salía como su
    // propio párrafo de celda: el Word contaba "1" + "er" como dos
    // palabras y el título salía partido. Un grupo con texto no
    // desplazado no se toca: es el caso que justifica la tolerancia
    // estricta (texto de celda fusionada centrado entre dos filas).
    let mut i = 0usize;
    while i < grupos.len() {
        if grupos[i].is_empty() || grupos[i].iter().all(|f| f.desplazamiento == 0.0) {
            i += 1;
            continue;
        }
        if !grupos[i].iter().all(|f| f.desplazamiento != 0.0) {
            // Grupo mixto (v0.46): la y del sufijo la comparte otro
            // texto del renglón ("CIENTÍFICO" a la misma y que el
            // "er" de "1er"), así que el sufijo quedó en el grupo
            // de ese texto y su dígito en otro: sin moverlo, la
            // celda salía con dos párrafos ("er" y "1"). Solo se
            // mueven los desplazados que van pegados a un fragmento
            // sin desplazar del grupo vecino (sin hueco de palabra:
            // son la misma palabra); el resto del grupo no se toca.
            let mut movidos = false;
            for &j in &[i.wrapping_sub(1), i + 1] {
                if j >= grupos.len() || grupos[j].is_empty() {
                    continue;
                }
                let grupo = std::mem::take(&mut grupos[i]);
                let mut quedan: Vec<Fragmento> = Vec::new();
                let mut van: Vec<Fragmento> = Vec::new();
                for f in grupo {
                    if f.desplazamiento == 0.0 {
                        quedan.push(f);
                        continue;
                    }
                    let pegado = grupos[j].iter().any(|g| {
                        g.desplazamiento == 0.0
                            && crate::lineas::pegado_a_palabra(&f, g)
                    });
                    if pegado {
                        van.push(f);
                    } else {
                        quedan.push(f);
                    }
                }
                grupos[i] = quedan;
                if !van.is_empty() {
                    grupos[j].extend(van);
                    movidos = true;
                }
                if grupos[i].is_empty()
                    || grupos[i].iter().all(|f| f.desplazamiento == 0.0)
                {
                    break;
                }
            }
            if movidos {
                // No se avanza i: el grupo puede tener otro
                // desplazado para el otro vecino (o estar vacío y
                // que el siguiente grupo ocupe su sitio).
                if grupos[i].is_empty() {
                    grupos.remove(i);
                }
            } else {
                i += 1;
            }
            continue;
        }
        // (v0.80, R108) El grupo base no es el más cercano en y:
        // en dos columnas, el renglón de la otra columna (a 0,7 pt
        // de la base) queda entre la base y su subíndice glifo a
        // glifo («k» + «e» + «f» en prosa), y elegir por dy
        // fundía contra la otra columna — no pegado, sin fusión,
        // y el «ef» salía como párrafo huérfano bajo la k. Manda
        // el vecino donde el grupo va pegado; dy solo desempata.
        let mut mejor: Option<(usize, f32)> = None;
        for j in 0..grupos.len() {
            if j == i || grupos[j].is_empty() {
                continue;
            }
            if grupos[j].iter().all(|f| f.desplazamiento != 0.0) {
                continue;
            }
            if (grupos[j][0].y - grupos[i][0].y).abs() > 5.0 {
                continue;
            }
            let pegado = grupos[i].iter().all(|f| {
                grupos[j]
                    .iter()
                    .any(|g| g.desplazamiento == 0.0 && crate::lineas::pegado_a_palabra(f, g))
            });
            if !pegado {
                continue;
            }
            let dy = (grupos[j][0].y - grupos[i][0].y).abs();
            if mejor.map_or(true, |(_, d)| dy < d) {
                mejor = Some((j, dy));
            }
        }
        let Some((j, _)) = mejor else {
            i += 1;
            continue;
        };
        // (v0.46, corrección) El grupo solo se funde si TODOS sus
        // fragmentos van pegados fin-a-inicio a un fragmento sin
        // desplazar del grupo vecino (ver `pegado_a_palabra`): un
        // sufijo va pegado a su palabra. El hueco medido contra el
        // rectángulo del grupo vecino y el ancho relativo (≤ 0,6×)
        // dejaban pasar un renglón entero apilado sobre su base: se
        // solapa en x con ella (el hueco medía 0) y puede ser más
        // estrecho que ella, y la fusión juntaba dos renglones en
        // un solo párrafo (palabras pegadas sin espacio) y colapsaba
        // la estructura de la tabla que los contenía.
        let todos_pegados = grupos[i].iter().all(|f| {
            grupos[j]
                .iter()
                .any(|g| g.desplazamiento == 0.0 && crate::lineas::pegado_a_palabra(f, g))
        });
        if todos_pegados {
            let movidos = grupos.remove(i);
            let destino = if j > i { j - 1 } else { j };
            grupos[destino].extend(movidos);
            // No se avanza i: la base puede absorber otro desplazado.
        } else {
            i += 1;
        }
    }
    grupos
        .into_iter()
        .map(|fs| {
            let mut fs = fs;
            fs.sort_by(|a, b| {
                a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal)
            });
            let y = fs[0].y;
            let x = fs[0].x;
            let tamano = fs.iter().map(|f| f.tamano).fold(0.0f32, f32::max);
            Linea {
                fragmentos: fs,
                x,
                y,
                tamano,
                capitular: None,
            }
        })
        .collect()
}

/// ¿Va cada lado centrado en su columna? Los centros de segmento son
/// estables entre renglones (≤8 pt) mientras al menos un borde se
/// mueve (>3 pt): el texto centrado se desplaza con su ancho, el
/// alineado queda clavado a un borde.
fn lados_centrados(region: &[Linea], config: &Config) -> bool {
    for col in 0..2 {
        let mut centros: Vec<f32> = Vec::new();
        let mut inicios: Vec<f32> = Vec::new();
        let mut fines: Vec<f32> = Vec::new();
        for linea in region {
            let segs = segmentos_de_linea(linea, config.hueco_segmento_min_pt);
            if segs.len() != 2 {
                return false;
            }
            let (x0, frags) = &segs[col];
            let x1 = frags
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max);
            centros.push((*x0 + x1) / 2.0);
            inicios.push(*x0);
            fines.push(x1);
        }
        let rango = |v: &[f32]| {
            v.iter().fold(0.0f32, |a, &b| a.max(b))
                - v.iter().fold(f32::INFINITY, |a, &b| a.min(b))
        };
        if rango(&centros) > 8.0 || (rango(&inicios) <= 3.0 && rango(&fines) <= 3.0) {
            return false;
        }
    }
    true
}

/// Intenta convertir una región en un bloque de dos columnas (firmas):
/// una sola fila con dos celdas. Devuelve None si la región no cumple
/// el patrón: todas las líneas con exactamente 2 segmentos, un canal
/// limpio entre izquierda y derecha, inicios de la izquierda muy
/// variables (texto centrado, no alineado) y huecos irregulares entre
/// líneas (espacio para firmar). Una tabla normal de dos columnas tiene
/// el paso regular y no cumple lo último. Las líneas vacías entre dos
/// renglones se reconstruyen desde el hueco (espacio para firmar).
pub(crate) fn bloque_dos_columnas(
    region: &[Linea],
    _ancho_pagina: f32,
    config: &Config,
    reglas: &[crate::pdf_entrada::ReglaHorizontal],
) -> Option<Bloque> {
    if region.len() < 2 {
        return None;
    }
    // El canal limpio entre izquierda y derecha es el requisito: si
    // no hay canal, no es un bloque de dos columnas.
    let (fin_izq, inicio_der) = canal_dos_columnas(region, config)?;
    // Irregularidad: el hueco mayor es mucho mayor que el menor
    // (espacio para firmar) y los inicios de la izquierda varían
    // (texto centrado, no alineado a la izquierda).
    let mut huecos: Vec<f32> = region
        .windows(2)
        .map(|w| w[1].y - w[0].y)
        .collect();
    huecos.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let (hueco_min, hueco_max) = match (huecos.first(), huecos.last()) {
        (Some(a), Some(b)) => (*a, *b),
        _ => return None,
    };
    let inicios_izq: Vec<f32> = region
        .iter()
        .map(|l| segmentos_de_linea(l, config.hueco_segmento_min_pt)[0].0)
        .collect();
    let min_izq = inicios_izq
        .iter()
        .fold(f32::INFINITY, |a, &b| a.min(b));
    let max_izq = inicios_izq
        .iter()
        .fold(f32::NEG_INFINITY, |a, &b| a.max(b));
    // (v0.48, W5) Dos caminos: con hueco para firmar (el de
    // siempre) o compacto sin hueco (dos renglones): un solo hueco
    // no dice nada de la regularidad del paso, así que ahí el hueco
    // irregular no puede exigirse; lo que distingue el bloque de
    // una tabla de dos columnas es que cada lado va centrado en su
    // columna (centros estables, bordes que se mueven), no alineado
    // a un borde, y que no hay regla horizontal cruzando el canal
    // entre los dos renglones (un separador de filas es una tabla
    // real, no un bloque de firmas sin bordes).
    let con_firma = hueco_max > 2.5 * hueco_min && max_izq - min_izq > 25.0;
    let compacto = region.len() == 2
        && lados_centrados(region, config)
        && !reglas.iter().any(|r| {
            r.y > region[0].y
                && r.y < region[region.len() - 1].y
                && r.x0 < inicio_der
                && r.x1 > fin_izq
        });
    if !con_firma && !compacto {
        return None;
    }
    // Paso típico entre renglones (el hueco menor): los huecos mayores
    // son líneas vacías (párrafos en blanco para firmar).
    let paso = hueco_min;
    let mut celdas: Vec<Celda> = Vec::new();
    for col in 0..2 {
        let mut celda = Celda::vacia();
        // El texto de las firmas va centrado en su celda.
        celda.centrado = true;
        let mut y_prev: Option<f32> = None;
        for linea in region {
            let segs = segmentos_de_linea(linea, config.hueco_segmento_min_pt);
            if let Some(y0) = y_prev {
                let hueco = linea.y - y0;
                let vacias = ((hueco / paso).round() as usize).saturating_sub(1);
                for _ in 0..vacias {
                    celda.lineas.push(Vec::new());
                    celda.lineas_x.push((0.0, 0.0));
                }
            }
            y_prev = Some(linea.y);
            let frags = &segs[col].1;
            let sub = Linea {
                fragmentos: frags.clone(),
                x: frags[0].x,
                y: linea.y,
                tamano: linea.tamano,
                capitular: None,
            };
            let x0 = frags.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
            let x1 = frags
                .iter()
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max);
            celda.lineas.push(sub.corridas(config));
            celda.lineas_x.push((x0, x1));
            celda.fin_x = celda.fin_x.max(x1);
        }
        celdas.push(celda);
    }
    // Anchos: las dos columnas son iguales y el texto va centrado en
    // cada una, así que el ancho de columna es la distancia entre los
    // centros de columna (mediana por línea, robusta a una línea
    // descentrada). El ancho anterior, medido desde los extremos del
    // texto, dejaba la tabla corta por la derecha: el texto no llega
    // al borde de la celda y la tabla de firmas abarca todo el ancho
    // útil. La tabla se coloca en el margen izquierdo (el escritor
    // alinea las tablas ahí), así que con dos columnas de ese ancho
    // queda centrada en la página como en el original.
    let mut centros_izq: Vec<f32> = Vec::new();
    let mut centros_der: Vec<f32> = Vec::new();
    for linea in region {
        let segs = segmentos_de_linea(linea, config.hueco_segmento_min_pt);
        if segs.len() != 2 {
            continue;
        }
        let x1i = segs[0]
            .1
            .iter()
            .map(|f| f.x + f.ancho)
            .fold(0.0f32, f32::max);
        let x1d = segs[1]
            .1
            .iter()
            .map(|f| f.x + f.ancho)
            .fold(0.0f32, f32::max);
        centros_izq.push((segs[0].0 + x1i) / 2.0);
        centros_der.push((segs[1].0 + x1d) / 2.0);
    }
    let mediana = |mut v: Vec<f32>| -> f32 {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    let ancho_col = (mediana(centros_der) - mediana(centros_izq)).max(12.0);
    let anchos = vec![ancho_col, ancho_col];
    Some(Bloque::Tabla {
        anchos_pt: anchos,
        encabezado: None,
        filas: vec![celdas],
        // El bloque de firmas no tiene bordes dibujados en el PDF.
        con_bordes: false,
        bordes_medidos: None,
        titulo: None,
        // Una sola fila: no hay paso entre filas que medir; el relleno
        // queda en 0 (no se inventa).
        medidas_fila: Vec::new(),
        relleno_vertical_pt: 0.0,
        // Sin posición medida (v0.41): la tabla de firmas se coloca
        // en el margen izquierdo a propósito y sus anchos ya la
        // centran como en el original; el comparador no la mueve.
        x_pt: None,
        sangria_pt: 0.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lineas::VertAlign;

    fn corrida(texto: &str, tamano: f32) -> Corrida {
        Corrida {
            texto: texto.to_string(),
            negrita: false,
            cursiva: false,
            subrayado: false,
            tachado: false,
            vert_align: VertAlign::Ninguno,
            resaltado: None,
            tamano,
            fuente: String::new(),
            color: None,
            enlace: None,
            enlace_interno: None,
            nota_pie: None,
            campo_formulario: None,
            lang: None,
            espaciado_letra_pt: 0.0,
        }
    }

    fn parrafo_capitular() -> Bloque {
        Bloque::Parrafo {
            corridas: vec![
                corrida("E", 30.0),
                corrida("ste volumen no hubiera nacido sin la iniciativa de Rafael Rodrigo.", 10.5),
            ],
            estilo: Estilo::Normal,
            lista: None,
            espacio_antes_pt: 0.0,
            espacio_despues_pt: 6.0,
            centrado: false,
            justificado: false,
            colgante_pt: 0.0,
            sangria_derecha_pt: None,
            alineacion_derecha: false,
            sombreado: None,
            capitular: Some(3),
            sangria_izquierda_pt: None,
            keep_next: false,
            titulo_por_rol: false,
            fin: (500.0, 10.5),
            paso_linea_pt: 12.6,
            borde_inferior: None,
            linea_exacta_panel: false,
        }
    }

    fn parrafo_simple(texto: &str, estilo: Estilo, y: f32, tamano: f32) -> (Bloque, f32) {
        (
            Bloque::Parrafo {
                corridas: vec![corrida(texto, tamano)],
                estilo,
                lista: None,
                espacio_antes_pt: 0.0,
                espacio_despues_pt: 6.0,
                centrado: false,
                justificado: false,
                colgante_pt: 0.0,
                sangria_derecha_pt: None,
                alineacion_derecha: false,
                sombreado: None,
                capitular: None,
                sangria_izquierda_pt: None,
                keep_next: false,
                titulo_por_rol: false,
                fin: (y, tamano),
                paso_linea_pt: 0.0,
                borde_inferior: None,
                linea_exacta_panel: false,
            },
            y,
        )
    }

    fn texto_bloque(b: &Bloque) -> String {
        match b {
            Bloque::Parrafo { corridas, .. } => {
                corridas.iter().map(|c| c.texto.as_str()).collect()
            }
            _ => String::new(),
        }
    }

    fn fragmento_despl(
        texto: &str,
        x: f32,
        y: f32,
        tamano: f32,
        ancho: f32,
        desplazamiento: f32,
    ) -> Fragmento {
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
            desplazamiento,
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

    #[test]
    fn sublineas_no_funde_renglon_apilado() {
        // (v0.46, corrección) Un renglón entero marcado como
        // desplazado por el pase de fusión (su base es una línea con
        // capitular, así que el tope 0,45× llega) no se funde con su
        // renglón base: se solapa en x con él y va 2,29 pt después
        // de la capitular — no va pegado a ninguna palabra suya.
        let linea = crate::lineas::Linea {
            fragmentos: vec![
                fragmento_despl("M", 200.76, 291.68, 29.83, 27.20, 0.0),
                fragmento_despl(
                    "históricamente una fértil fuente de",
                    230.25,
                    291.68,
                    10.29,
                    146.63,
                    0.0,
                ),
                fragmento_despl(
                    "mitos que la ciencia, poco a poco,",
                    230.25,
                    304.54,
                    10.29,
                    143.72,
                    12.86,
                ),
            ],
            x: 200.76,
            y: 291.68,
            tamano: 29.83,
            capitular: None,
        };
        let subs = sublineas_de_linea(&linea, &Config::default());
        assert_eq!(subs.len(), 2);
    }

    #[test]
    fn sublineas_no_funde_bloque_de_otra_columna() {
        // (v0.46, corrección) Un bloque de otra columna marcado como
        // desplazado por el pase de fusión (cabe entre dos bloques
        // mayores sin solaparlos en x) no se funde: está a 35 pt de
        // la palabra más cercana, no pegado a ella.
        let linea = crate::lineas::Linea {
            fragmentos: vec![
                fragmento_despl("La extraña familia helada", 61.36, 92.33, 11.31, 132.36, 0.0),
                fragmento_despl(
                    "órbitas poco excéntricas situadas a",
                    228.67,
                    89.63,
                    7.71,
                    124.71,
                    -2.70,
                ),
                fragmento_despl("Los límites del Sistema", 415.12, 92.33, 11.31, 118.09, 0.0),
            ],
            x: 61.36,
            y: 92.33,
            tamano: 11.31,
            capitular: None,
        };
        let subs = sublineas_de_linea(&linea, &Config::default());
        assert_eq!(subs.len(), 2);
    }

    #[test]
    fn sublineas_mueve_sufijo_de_grupo_mixto() {
        // (v0.46) El sufijo comparte grupo con otro texto a su
        // misma y ("CIENTÍFICO") y su dígito está en otro grupo:
        // solo el sufijo se mueve al grupo del dígito; el resto
        // del grupo no se toca.
        let linea = crate::lineas::Linea {
            fragmentos: vec![
                fragmento_despl("1", 44.33, 224.98, 4.64, 2.65, 0.0),
                fragmento_despl("er", 46.98, 223.44, 2.70, 2.64, -1.54),
                fragmento_despl("CIENTÍFICO", 100.0, 223.44, 9.0, 50.0, 0.0),
            ],
            x: 44.33,
            y: 224.98,
            tamano: 9.0,
            capitular: None,
        };
        let subs = sublineas_de_linea(&linea, &Config::default());
        assert_eq!(subs.len(), 2);
        let mut textos: Vec<Vec<&str>> = subs
            .iter()
            .map(|l| l.fragmentos.iter().map(|f| f.texto.as_str()).collect())
            .collect();
        textos.sort();
        assert_eq!(textos, vec![vec!["1", "er"], vec!["CIENTÍFICO"]]);
    }

    #[test]
    fn sublineas_funde_sufijo_desplazado_solo_en_celda() {
        // (v0.46) "1" + "er" solos en su celda: la base es solo el
        // dígito, así que el ancho relativo (~1,0) no decide; manda
        // que el sufijo va pegado a su palabra (hueco 0).
        let linea = crate::lineas::Linea {
            fragmentos: vec![
                fragmento_despl("1", 44.33, 224.98, 4.64, 2.65, 0.0),
                fragmento_despl("er", 46.98, 223.44, 2.70, 2.64, -1.54),
            ],
            x: 44.33,
            y: 224.98,
            tamano: 4.64,
            capitular: None,
        };
        let subs = sublineas_de_linea(&linea, &Config::default());
        assert_eq!(subs.len(), 1);
        let textos: Vec<&str> = subs[0]
            .fragmentos
            .iter()
            .map(|f| f.texto.as_str())
            .collect();
        assert_eq!(textos, vec!["1", "er"]);
    }

    #[test]
    fn sublineas_funde_subindice_tras_la_otra_columna() {
        // (v0.80, R108) «k» + «e» + «f» glifo a glifo en la
        // columna izquierda y el renglón de la derecha a 0,7 pt
        // de la base, entre la base y el subíndice: el grupo
        // desplazado se funde donde va pegado, no con el vecino
        // más cercano en y.
        let linea = crate::lineas::Linea {
            fragmentos: vec![
                fragmento_despl("efectiva", 126.8, 672.0, 10.5, 33.2, 0.0),
                fragmento_despl("k", 164.1, 672.0, 10.5, 4.7, 0.0),
                fragmento_despl("e", 168.7, 674.8, 8.7, 3.9, 2.85),
                fragmento_despl("f", 172.6, 674.8, 8.7, 2.9, 2.85),
                fragmento_despl(" ", 175.5, 672.0, 10.5, 4.1, 0.0),
                fragmento_despl("se", 179.6, 672.0, 10.5, 8.7, 0.0),
                fragmento_despl("de película fina", 309.1, 672.7, 10.5, 69.3, 0.0),
            ],
            x: 126.8,
            y: 672.0,
            tamano: 10.5,
            capitular: None,
        };
        let subs = sublineas_de_linea(&linea, &Config::default());
        assert_eq!(subs.len(), 2, "base izquierda y otra columna");
        let izquierda = subs
            .iter()
            .find(|l| l.fragmentos.iter().any(|f| f.texto == "k"))
            .expect("renglón de la k");
        let textos: Vec<&str> = izquierda
            .fragmentos
            .iter()
            .map(|f| f.texto.as_str())
            .collect();
        assert_eq!(textos, vec!["efectiva", "k", "e", "f", " ", "se"]);
    }

    #[test]
    fn sublineas_no_funde_texto_centrado_sin_desplazar() {
        // Dos renglones a 0,6 pt sin desplazar (texto de celda
        // fusionada centrado): no se tocan, es el caso que justifica
        // la tolerancia estricta.
        let linea = crate::lineas::Linea {
            fragmentos: vec![
                fragmento_despl("A", 100.0, 100.0, 10.0, 7.0, 0.0),
                fragmento_despl("B", 100.0, 100.6, 10.0, 7.0, 0.0),
            ],
            x: 100.0,
            y: 100.0,
            tamano: 10.0,
            capitular: None,
        };
        let subs = sublineas_de_linea(&linea, &Config::default());
        assert_eq!(subs.len(), 2);
    }

    #[test]
    fn fragmento_simbolo_se_funde_con_el_parrafo_anterior() {
        let mut bloques = vec![
            parrafo_simple("El cuerpo del párrafo anterior.", Estilo::Normal, 100.0, 10.0),
            parrafo_simple("ˆ", Estilo::Titulo2, 112.0, 18.0),
        ];
        assert_eq!(fusionar_fragmentos(&mut bloques), 1);
        assert_eq!(bloques.len(), 1);
        assert_eq!(
            texto_bloque(&bloques[0].0),
            "El cuerpo del párrafo anterior. ˆ"
        );
    }

    #[test]
    fn fragmento_simbolo_se_funde_con_el_siguiente_si_el_anterior_es_titulo() {
        let mut bloques = vec![
            parrafo_simple("1 INTRODUCTION", Estilo::Titulo2, 100.0, 18.0),
            parrafo_simple("˜", Estilo::Titulo2, 112.0, 18.0),
            parrafo_simple("El cuerpo que sigue.", Estilo::Normal, 124.0, 10.0),
        ];
        assert_eq!(fusionar_fragmentos(&mut bloques), 1);
        assert_eq!(bloques.len(), 2);
        assert_eq!(texto_bloque(&bloques[1].0), "˜ El cuerpo que sigue.");
    }

    #[test]
    fn fragmento_con_letra_o_numero_no_se_funde() {
        // 'f' (variable matemática), 'I' (número de sección) y '3'
        // (folio) son de 1 carácter pero alfanuméricos: no se tocan.
        for texto in ["f", "I", "3", "ˆ S", "˜ (1)"] {
            let mut bloques = vec![
                parrafo_simple("El cuerpo del párrafo anterior.", Estilo::Normal, 100.0, 10.0),
                parrafo_simple(texto, Estilo::Titulo2, 112.0, 18.0),
            ];
            assert_eq!(fusionar_fragmentos(&mut bloques), 0, "texto={}", texto);
            assert_eq!(bloques.len(), 2);
        }
    }

    #[test]
    fn fragmento_lejos_del_cuerpo_no_se_funde() {
        // Hueco de 40 pt (salto de sección): no es un renglón.
        let mut bloques = vec![
            parrafo_simple("El cuerpo del párrafo anterior.", Estilo::Normal, 100.0, 10.0),
            parrafo_simple("ˆ", Estilo::Titulo2, 140.0, 18.0),
        ];
        assert_eq!(fusionar_fragmentos(&mut bloques), 0);
        assert_eq!(bloques.len(), 2);
    }

    #[test]
    fn capitular_y_pie_no_se_funden() {
        // Letra capitular sola: su párrafo lleva capitular.
        let mut b = parrafo_capitular();
        if let Bloque::Parrafo { corridas, capitular, .. } = &mut b {
            corridas.truncate(1);
            *capitular = Some(2);
        }
        let y_letra = 100.0;
        let mut bloques = vec![
            (b, y_letra),
            parrafo_simple("El cuerpo que sigue.", Estilo::Normal, 112.0, 10.0),
        ];
        assert_eq!(fusionar_fragmentos(&mut bloques), 0);
        // Pie de figura (keep_next) tampoco.
        let mut bloques = vec![
            parrafo_simple("ˆ", Estilo::Titulo2, 100.0, 18.0),
            parrafo_simple("Figura 1. La foto.", Estilo::Normal, 112.0, 8.0),
        ];
        if let Bloque::Parrafo { keep_next, .. } = &mut bloques[1].0 {
            *keep_next = true;
        }
        assert_eq!(fusionar_fragmentos(&mut bloques), 0);
    }

    #[test]
    fn capitular_se_parte_en_letra_y_texto() {
        let out = partir_capitular(parrafo_capitular(), 100.0);
        assert_eq!(out.len(), 2);
        let (letra, texto) = match (&out[0], &out[1]) {
            (
                Bloque::Parrafo {
                    corridas: c1,
                    capitular: cap1,
                    espacio_despues_pt: d1,
                    keep_next: k1,
                    fin: f1,
                    paso_linea_pt: p1,
                    ..
                },
                Bloque::Parrafo {
                    corridas: c2,
                    capitular: cap2,
                    espacio_despues_pt: d2,
                    fin: f2,
                    ..
                },
            ) => ((c1, cap1, d1, k1, f1, p1), (c2, cap2, d2, f2)),
            _ => panic!("se esperaban dos párrafos"),
        };
        // Letra sola con su marco, sin hueco después, con keepNext.
        assert_eq!(letra.0.len(), 1);
        assert_eq!(letra.0[0].texto, "E");
        assert_eq!(*letra.1, Some(3));
        assert_eq!(*letra.2, 0.0);
        assert!(*letra.3);
        assert_eq!(*letra.4, (100.0, 10.5));
        assert_eq!(*letra.5, 12.6);
        // Texto aparte, sin marco, con el después original y el fin.
        assert_eq!(texto.0.len(), 1);
        assert!(texto.0[0].texto.starts_with("ste volumen"));
        assert_eq!(*texto.1, None);
        assert_eq!(*texto.2, 6.0);
        assert_eq!(*texto.3, (500.0, 10.5));
    }

    #[test]
    fn capitular_no_se_parte_si_es_lista_o_sin_texto() {
        // Ítem de lista: la numeración no se parte.
        let mut b = parrafo_capitular();
        if let Bloque::Parrafo { lista, .. } = &mut b {
            *lista = Some(Lista {
                nivel: 0,
                num_id: 1,
                inicios: [None; 3],
                sangria_texto_pt: -1.0,
                colgante_pt: -1.0,
                vineta: None,
            });
        }
        assert_eq!(partir_capitular(b, 100.0).len(), 1);
        // Sin capitular: pasa tal cual.
        let mut b = parrafo_capitular();
        if let Bloque::Parrafo { capitular, .. } = &mut b {
            *capitular = None;
        }
        assert_eq!(partir_capitular(b, 100.0).len(), 1);
        // Letra sola sin texto detrás: nada que partir.
        let mut b = parrafo_capitular();
        if let Bloque::Parrafo { corridas, .. } = &mut b {
            corridas.truncate(1);
        }
        assert_eq!(partir_capitular(b, 100.0).len(), 1);
    }

    // ---- (v0.43, punto 6) Agrupar párrafos: H2 en fragmentos ----

    fn frag_linea(
        texto: &str,
        x: f32,
        y: f32,
        tamano: f32,
        ancho: f32,
        negrita: bool,
    ) -> crate::pdf_entrada::Fragmento {
        crate::pdf_entrada::Fragmento {
            texto: texto.to_string(),
            x,
            y,
            tamano,
            negrita,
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

    fn linea_frag(
        texto: &str,
        x: f32,
        y: f32,
        tamano: f32,
        ancho: f32,
        negrita: bool,
    ) -> Linea {
        Linea {
            fragmentos: vec![frag_linea(texto, x, y, tamano, ancho, negrita)],
            x,
            y,
            tamano,
            capitular: None,
        }
    }

    fn frag_lista(texto: &str, x: f32, y: f32, tamano: f32, ancho: f32) -> Fragmento {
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

    fn linea_lista(frags: Vec<Fragmento>, y: f32, tamano: f32) -> Linea {
        let x = frags[0].x;
        Linea {
            fragmentos: frags,
            x,
            y,
            tamano,
            capitular: None,
        }
    }

    fn texto_lineas(lineas: &[Linea]) -> Vec<String> {
        lineas
            .iter()
            .map(|l| texto_linea(l, &Config::default()))
            .collect()
    }

    #[test]
    fn linea_fragmento_simbolo_se_funde_con_la_vecina() {
        // 'ˆ' sola entre dos líneas de cuerpo: se une a la más
        // cercana (la anterior, a un renglón) y no queda línea propia.
        let lineas = vec![
            linea_frag("El cuerpo anterior.", 72.0, 100.0, 10.0, 120.0, false),
            linea_frag("ˆ", 200.0, 112.0, 10.0, 7.0, true),
            linea_frag("El cuerpo siguiente.", 72.0, 124.0, 10.0, 130.0, false),
        ];
        let out = fusionar_lineas_fragmento(lineas, &Config::default());
        assert_eq!(out.len(), 2);
        let textos = texto_lineas(&out);
        assert!(textos[0].contains('ˆ'), "textos={:?}", textos);
        assert_eq!(textos[1], "El cuerpo siguiente.");
    }

    #[test]
    fn linea_fragmento_letra_y_formula_se_funden() {
        // 'f' (variable) y 'ˆ t ˆ t' (pieza de fórmula) se funden con
        // la línea de la ecuación; '˜ (1)' (número de ecuación con
        // tilde) también. Ninguna queda como línea propia.
        let lineas = vec![
            linea_frag("da = S = S · α (1)", 300.0, 100.0, 10.0, 110.0, true),
            linea_frag("f", 320.0, 112.0, 10.0, 6.0, true),
            linea_frag("ˆ t ˆ t", 310.0, 124.0, 10.0, 30.0, true),
            linea_frag("˜ (1)", 320.0, 136.0, 10.0, 20.0, true),
        ];
        let out = fusionar_lineas_fragmento(lineas, &Config::default());
        assert_eq!(out.len(), 1, "textos={:?}", texto_lineas(&out));
        let texto = texto_linea(&out[0], &Config::default());
        assert!(texto.contains('f'), "texto={}", texto);
        assert!(texto.contains('ˆ'), "texto={}", texto);
        assert!(texto.contains('˜'), "texto={}", texto);
    }

    #[test]
    fn linea_fragmento_no_se_funde_sin_vecina_cercana_ni_en_otra_columna() {
        // Hueco de 40 pt (salto de sección): no es un renglón.
        let lineas = vec![
            linea_frag("El cuerpo anterior.", 72.0, 100.0, 10.0, 120.0, false),
            linea_frag("ˆ", 200.0, 140.0, 10.0, 7.0, true),
        ];
        let out = fusionar_lineas_fragmento(lineas, &Config::default());
        assert_eq!(out.len(), 2);
        // Otra columna (sin solape en x): no se toca aunque la y sea
        // cercana.
        let lineas = vec![
            linea_frag("Columna izquierda.", 72.0, 100.0, 10.0, 120.0, false),
            linea_frag("ˆ", 400.0, 112.0, 10.0, 7.0, true),
        ];
        let out = fusionar_lineas_fragmento(lineas, &Config::default());
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn linea_fragmento_no_toca_numeral_romano_ni_palabra_corta() {
        // 'I' (número de parte), 'II' y 'No' (palabra de 2 letras)
        // pueden ser títulos reales: no se funden.
        for texto in ["I", "II", "No", "Si", "Model 1"] {
            let lineas = vec![
                linea_frag("El cuerpo anterior.", 72.0, 100.0, 10.0, 120.0, false),
                linea_frag(texto, 200.0, 112.0, 10.0, 20.0, true),
            ];
            let out = fusionar_lineas_fragmento(lineas, &Config::default());
            assert_eq!(out.len(), 2, "texto={}", texto);
        }
    }

    #[test]
    fn ristra_de_letras_sueltas_no_se_funde_sin_linea_real() {
        // form-bad-fields-array: una columna de «w» sueltas no es
        // una fórmula partida: sin línea real que las ancle, cada
        // una se queda en su línea y no se pegan en «wwww».
        let lineas = vec![
            linea_frag("w", 72.0, 100.0, 10.0, 7.0, false),
            linea_frag("w", 72.0, 112.0, 10.0, 7.0, false),
            linea_frag("w", 72.0, 124.0, 10.0, 7.0, false),
            linea_frag("w", 72.0, 136.0, 10.0, 7.0, false),
        ];
        let out = fusionar_lineas_fragmento(lineas, &Config::default());
        assert_eq!(out.len(), 4, "textos={:?}", texto_lineas(&out));
    }

    #[test]
    fn letra_suelta_solo_se_funde_con_linea_de_formula() {
        // form-bad-fields-array: la columna de «w» bajo «I need
        // another page» no se pega a la línea de cuerpo (saldría
        // «pagewwww…»); la variable 'f' sí se funde con la línea
        // de la fórmula, que trae operadores.
        let lineas = vec![
            linea_frag("I need another page", 56.8, 381.8, 10.0, 90.0, false),
            linea_frag("w", 56.8, 394.5, 10.0, 7.0, false),
            linea_frag("w", 56.8, 407.2, 10.0, 7.0, false),
        ];
        let out = fusionar_lineas_fragmento(lineas, &Config::default());
        assert_eq!(out.len(), 3, "textos={:?}", texto_lineas(&out));
        let lineas = vec![
            linea_frag("da = S = S · α (1)", 300.0, 100.0, 10.0, 170.0, false),
            linea_frag("f", 320.0, 112.0, 10.0, 8.0, false),
        ];
        let out = fusionar_lineas_fragmento(lineas, &Config::default());
        assert_eq!(out.len(), 1, "textos={:?}", texto_lineas(&out));
    }

    #[test]
    fn titulo_envuelto_en_dos_renglones_se_une() {
        // Cosmos p. 126: 'SN1993J: Interacción' + 'con el medio'
        // (11,5 pt, negrita, mismo color) en dos renglones con x
        // distinta (título centrado) se agrupan en un solo párrafo.
        let mut l1 = linea_frag("SN1993J: Interacción", 100.0, 100.0, 11.5, 130.0, true);
        l1.fragmentos[0].color = Some((0x19, 0x48, 0xA0));
        let mut l2 = linea_frag("con el medio", 140.0, 114.0, 11.5, 70.0, true);
        l2.fragmentos[0].color = Some((0x19, 0x48, 0xA0));
        let lineas = vec![l1, l2];
        let mut estado = EstadoListas {
            ultimo_tipo: None,
            ultimo_comp: Vec::new(),
            ultimos_nivel: [None; 3],
            primeros: [None; 3],
            siguiente_num_id: 2,
            ultimo_num_id_vineta: 0,
            vinetas_nivel: [None; 9],
            x_base: 0.0,
        };
        let mut muestras_paso = Vec::new();
        let mut muestras_despues = Vec::new();
        let mut muestras_despues_lista = Vec::new();
        let mut primera_info = None;
        let bloques = lineas_a_parrafos(
            &lineas,
            &mut estado,
            &mut muestras_paso,
            &mut muestras_despues,
            &mut muestras_despues_lista,
            &mut primera_info,
            None,
            306.0,
            1.2,
            0.0,
            &[],
            &[],
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &Config::default(),
            10.29,
        );
        assert_eq!(bloques.len(), 1, "bloques={:?}", bloques.len());
        assert_eq!(
            texto_bloque(&bloques[0].0),
            "SN1993J: Interacción con el medio"
        );
        assert_eq!(
            match &bloques[0].0 {
                Bloque::Parrafo { estilo, .. } => *estilo,
                _ => Estilo::Normal,
            },
            Estilo::Titulo2
        );
    }

    // ---- (v0.60, R13) Listas multinivel ----

    fn lista_de(b: &Bloque) -> Option<Lista> {
        match b {
            Bloque::Parrafo { lista, .. } => *lista,
            _ => None,
        }
    }

    fn bloques_multinivel(lineas: &[Linea]) -> Vec<(Bloque, f32)> {
        let mut estado = EstadoListas {
            ultimo_tipo: None,
            ultimo_comp: Vec::new(),
            ultimos_nivel: [None; 3],
            primeros: [None; 3],
            siguiente_num_id: 2,
            ultimo_num_id_vineta: 0,
            vinetas_nivel: [None; 9],
            x_base: 0.0,
        };
        let mut muestras_paso = Vec::new();
        let mut muestras_despues = Vec::new();
        let mut muestras_despues_lista = Vec::new();
        let mut primera_info = None;
        lineas_a_parrafos(
            lineas,
            &mut estado,
            &mut muestras_paso,
            &mut muestras_despues,
            &mut muestras_despues_lista,
            &mut primera_info,
            None,
            306.0,
            1.2,
            0.0,
            &[],
            &[],
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &Config::default(),
            10.29,
        )
    }

    #[test]
    fn lista_multinivel_mismo_numid_y_niveles() {
        // (v0.60, R13) Fixture 1., 1.1, 1.2, 2., 2.1, 3. (sub-ítems
        // a +36 pt): 6 párrafos, mismo numId, ilvl 0/1/1/0/1/0, y el
        // primer valor de cada nivel en su primer ítem.
        let lineas = vec![
            linea_frag("1. Primer punto", 36.0, 100.0, 11.0, 90.0, false),
            linea_frag("1.1. Subpunto uno", 72.0, 114.0, 11.0, 100.0, false),
            linea_frag("1.2. Subpunto dos", 72.0, 128.0, 11.0, 100.0, false),
            linea_frag("2. Segundo punto", 36.0, 142.0, 11.0, 90.0, false),
            linea_frag("2.1. Subpunto", 72.0, 156.0, 11.0, 80.0, false),
            linea_frag("3. Tercer punto", 36.0, 170.0, 11.0, 90.0, false),
        ];
        let bloques = bloques_multinivel(&lineas);
        assert_eq!(bloques.len(), 6, "bloques={:?}", bloques.len());
        let textos: Vec<String> = bloques.iter().map(|(b, _)| texto_bloque(b)).collect();
        assert_eq!(
            textos,
            vec![
                "Primer punto",
                "Subpunto uno",
                "Subpunto dos",
                "Segundo punto",
                "Subpunto",
                "Tercer punto",
            ]
        );
        let listas: Vec<Lista> = bloques
            .iter()
            .map(|(b, _)| lista_de(b).expect("cada ítem es lista"))
            .collect();
        assert!(
            listas.iter().all(|l| l.num_id == 2),
            "mismo numId: {:?}",
            listas
        );
        let niveles: Vec<u32> = listas.iter().map(|l| l.nivel).collect();
        assert_eq!(niveles, vec![0, 1, 1, 0, 1, 0], "niveles={:?}", niveles);
        assert_eq!(listas[0].inicios, [Some(1), None, None]);
        assert_eq!(listas[1].inicios, [None, Some(1), None]);
        assert_eq!(listas[2].inicios, [None; 3]);
    }

    #[test]
    fn subitem_huerfano_queda_como_texto() {
        // (v0.60, R13) «2.1.» sin un «2.» previo no es sub-ítem: se
        // deja como párrafo normal con el número como texto literal.
        let lineas = vec![
            linea_frag("1. Primer punto", 36.0, 100.0, 11.0, 90.0, false),
            linea_frag("2.1. Subpunto huérfano", 72.0, 114.0, 11.0, 130.0, false),
        ];
        let bloques = bloques_multinivel(&lineas);
        assert_eq!(bloques.len(), 2, "bloques={:?}", bloques.len());
        assert!(lista_de(&bloques[0].0).is_some());
        assert!(lista_de(&bloques[1].0).is_none(), "el huérfano no es lista");
        assert!(texto_bloque(&bloques[1].0).starts_with("2.1."));
    }

    #[test]
    fn simple_indentado_no_sube_de_nivel() {
        // (v0.60, R13) El caso evolución: «3.» indentado (+36 pt)
        // sigue en ilvl 0 con el mismo numId; antes salía ilvl 1 y
        // Word lo mostraba como «1.». La sangría sola nunca crea
        // un sub-nivel sin etiqueta compuesta.
        let lineas = vec![
            linea_frag("1. A", 36.0, 100.0, 11.0, 40.0, false),
            linea_frag("2. B", 36.0, 114.0, 11.0, 40.0, false),
            linea_frag("3. C", 72.0, 128.0, 11.0, 40.0, false),
        ];
        let bloques = bloques_multinivel(&lineas);
        assert_eq!(bloques.len(), 3, "bloques={:?}", bloques.len());
        let listas: Vec<Lista> = bloques
            .iter()
            .map(|(b, _)| lista_de(b).expect("cada ítem es lista"))
            .collect();
        assert!(listas.iter().all(|l| l.num_id == 2));
        assert_eq!(
            listas.iter().map(|l| l.nivel).collect::<Vec<_>>(),
            vec![0, 0, 0],
            "el indentado sigue en nivel 0"
        );
    }

    #[test]
    fn titulo_envuelto_no_se_une_si_la_continuacion_es_mayuscula() {
        // Dos títulos reales seguidos ('El final' tras 'La pista')
        // empiezan en mayúscula: no se unen.
        let l1 = linea_frag("La pista", 100.0, 100.0, 11.5, 60.0, true);
        let l2 = linea_frag("El final", 140.0, 114.0, 11.5, 60.0, true);
        let mut estado = EstadoListas {
            ultimo_tipo: None,
            ultimo_comp: Vec::new(),
            ultimos_nivel: [None; 3],
            primeros: [None; 3],
            siguiente_num_id: 2,
            ultimo_num_id_vineta: 0,
            vinetas_nivel: [None; 9],
            x_base: 0.0,
        };
        let mut muestras_paso = Vec::new();
        let mut muestras_despues = Vec::new();
        let mut muestras_despues_lista = Vec::new();
        let mut primera_info = None;
        let bloques = lineas_a_parrafos(
            &[l1, l2],
            &mut estado,
            &mut muestras_paso,
            &mut muestras_despues,
            &mut muestras_despues_lista,
            &mut primera_info,
            None,
            306.0,
            1.2,
            0.0,
            &[],
            &[],
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &Config::default(),
            10.29,
        );
        assert_eq!(bloques.len(), 2);
    }

    #[test]
    fn titulo_no_se_traga_su_primera_linea_de_cuerpo() {
        // Regresión 2404/UMURF/268346: sin tope de palabras juntas y
        // con ±2 pt, la regla unía el título con su primera línea de
        // cuerpo ('1.1 Datasets and Training and Testing' + cuerpo,
        // 'References' + 'M. Gallagher…') y el título se perdía a
        // Normal; el título de tabla de 10 palabras ('No. 1017.
        // Retail Trade…' + '1998 and 1999') se unía y encadenaba la
        // nota entre corchetes en un párrafo Normal. Casos: (a) más
        // de 8 palabras juntas; (b) cuerpo 2 pt por debajo del
        // título; (c) título de tabla de 10 palabras juntas. Ninguno
        // se une.
        let casos: Vec<(Linea, Linea, f32)> = vec![
            (
                linea_frag("1.1 Datasets and Training and Testing", 100.0, 100.0, 11.0, 200.0, true),
                linea_frag("we use AdamW with a batch size of 192, an initial", 72.0, 112.0, 9.5, 220.0, true),
                10.0,
            ),
            (
                linea_frag("References", 100.0, 100.0, 12.0, 80.0, true),
                linea_frag("M. Gallagher, M. Laver and P. Mair., Representative Go-", 72.0, 113.0, 10.0, 220.0, true),
                10.0,
            ),
            (
                linea_frag("No. 1017. Retail Trade—Establishments, Employees, and Payroll:", 100.0, 100.0, 8.0, 300.0, true),
                linea_frag("1998 and 1999", 130.0, 110.0, 8.0, 90.0, true),
                6.5,
            ),
        ];
        for (l1, l2, cuerpo) in casos {
            let mut estado = EstadoListas {
                ultimo_tipo: None,
                ultimo_comp: Vec::new(),
            ultimos_nivel: [None; 3],
            primeros: [None; 3],
                siguiente_num_id: 2,
                ultimo_num_id_vineta: 0,
                vinetas_nivel: [None; 9],
                x_base: 0.0,
            };
            let mut muestras_paso = Vec::new();
            let mut muestras_despues = Vec::new();
            let mut muestras_despues_lista = Vec::new();
            let mut primera_info = None;
            let bloques = lineas_a_parrafos(
                &[l1.clone(), l2.clone()],
                &mut estado,
                &mut muestras_paso,
                &mut muestras_despues,
                &mut muestras_despues_lista,
                &mut primera_info,
                None,
                306.0,
                1.2,
                0.0,
                &[],
                &[],
                &[],
                (53.0, 51.0, 53.0, 53.0),
                &Config::default(),
                cuerpo,
            );
            assert_eq!(
                bloques.len(),
                2,
                "se unió indebidamente: {:?} + {:?}",
                texto_linea(&l1, &Config::default()),
                texto_linea(&l2, &Config::default())
            );
        }
    }

    /// Ejecuta lineas_a_parrafos sobre unas líneas con un cuerpo dado
    /// (v0.60, R10): el andamiaje que repiten los tests de títulos.
    fn bloques_r10(lineas: &[Linea], cuerpo: f32) -> Vec<(Bloque, f32)> {
        let mut estado = EstadoListas {
            ultimo_tipo: None,
            ultimo_comp: Vec::new(),
            ultimos_nivel: [None; 3],
            primeros: [None; 3],
            siguiente_num_id: 2,
            ultimo_num_id_vineta: 0,
            vinetas_nivel: [None; 9],
            x_base: 0.0,
        };
        let mut muestras_paso = Vec::new();
        let mut muestras_despues = Vec::new();
        let mut muestras_despues_lista = Vec::new();
        let mut primera_info = None;
        lineas_a_parrafos(
            lineas,
            &mut estado,
            &mut muestras_paso,
            &mut muestras_despues,
            &mut muestras_despues_lista,
            &mut primera_info,
            None,
            306.0,
            1.2,
            0.0,
            &[],
            &[],
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &Config::default(),
            cuerpo,
        )
    }

    fn estilo_bloque(b: &Bloque) -> Estilo {
        match b {
            Bloque::Parrafo { estilo, .. } => *estilo,
            _ => Estilo::Normal,
        }
    }

    fn es_lista_bloque(b: &Bloque) -> bool {
        matches!(b, Bloque::Parrafo { lista: Some(_), .. })
    }

    #[test]
    fn titulo_suelto_numerado_no_se_funde_con_el_cuerpo() {
        // (v0.60, R10) (a) «1. ¿Qué es…?» 13 pt negrita + cuerpo
        // 11 pt misma x, hueco 19,7 pt: antes se tragaba el título
        // (fusión simple: hueco ≤ 1,6×13 y |11−13| ≤ 2) y salía
        // como ítem de lista Normal. Ahora son 2 bloques y el
        // título es ítem suelto con Heading.
        let l1 = linea_frag("1. ¿Qué es la fotosíntesis?", 72.0, 100.0, 13.0, 200.0, true);
        let l2 = linea_frag(
            "La fotosíntesis es el proceso mediante el cual las plantas convierten la luz.",
            72.0,
            119.7,
            11.0,
            400.0,
            false,
        );
        let bloques = bloques_r10(&[l1, l2], 11.0);
        assert_eq!(bloques.len(), 2);
        assert_eq!(estilo_bloque(&bloques[0].0), Estilo::Titulo2);
        assert!(es_lista_bloque(&bloques[0].0));
        assert_eq!(texto_bloque(&bloques[0].0), "¿Qué es la fotosíntesis?");
        assert_eq!(estilo_bloque(&bloques[1].0), Estilo::Normal);
    }

    #[test]
    fn r17_encabezado_numerado_11pt_se_separa_con_heading_y_numero_literal() {
        // (v0.61, R17) «2.2. VLM-based Document Content Extraction»
        // 11 pt negrita + cuerpo 10 pt misma x: antes salía como
        // ítem de lista fusionado con su párrafo (el número lo
        // quitaba el marcador de lista y el cuerpo heredaba su
        // sangría). Ahora son 2 bloques: el encabezado es párrafo
        // propio con Heading y el número queda como texto literal.
        let l1 = linea_frag(
            "2.2. VLM-based Document Content Extraction",
            72.0,
            100.0,
            11.0,
            220.0,
            true,
        );
        let l2 = linea_frag(
            "Document understanding and optical character recognition are crucial tasks.",
            72.0,
            113.0,
            10.0,
            400.0,
            false,
        );
        let bloques = bloques_r10(&[l1, l2], 10.0);
        assert_eq!(bloques.len(), 2);
        assert_eq!(estilo_bloque(&bloques[0].0), Estilo::Titulo2);
        assert!(!es_lista_bloque(&bloques[0].0));
        assert_eq!(
            texto_bloque(&bloques[0].0),
            "2.2. VLM-based Document Content Extraction"
        );
        assert_eq!(estilo_bloque(&bloques[1].0), Estilo::Normal);
    }

    #[test]
    fn r24_encabezado_numerado_12pt_se_separa_con_heading_y_numero_literal() {
        // (v0.62, R24) «4. OmniDocBench Evaluation Methodology»
        // 12 pt negrita + cuerpo 10 pt: la ventana de R17 era
        // (cuerpo, cuerpo+1,5) y dejaba fuera el 12 pt (el salto
        // es 2,0); ahora la ventana llega al umbral de título
        // (13 pt) y el encabezado es párrafo propio con Heading y
        // número literal, no ítem de lista.
        let l1 = linea_frag(
            "4. OmniDocBench Evaluation Methodology",
            72.0,
            100.0,
            12.0,
            220.0,
            true,
        );
        let l2 = linea_frag(
            "Reading order extraction is a fundamental task.",
            72.0,
            113.0,
            10.0,
            400.0,
            false,
        );
        let bloques = bloques_r10(&[l1, l2], 10.0);
        assert_eq!(bloques.len(), 2);
        assert_eq!(estilo_bloque(&bloques[0].0), Estilo::Titulo2);
        assert!(!es_lista_bloque(&bloques[0].0));
        assert_eq!(
            texto_bloque(&bloques[0].0),
            "4. OmniDocBench Evaluation Methodology"
        );
        assert_eq!(estilo_bloque(&bloques[1].0), Estilo::Normal);
    }

    #[test]
    fn r17_item_numerado_a_tamano_de_cuerpo_sigue_siendo_lista() {
        // (v0.61, R17) Guarda: un ítem numerado a tamaño de cuerpo
        // (10 pt, negrita) NO es encabezado: sigue siendo ítem de
        // lista con estilo Normal y el número lo genera Word.
        let l1 = linea_frag("2. Revisar el informe", 72.0, 100.0, 10.0, 150.0, true);
        let l2 = linea_frag(
            "El informe se revisa cada trimestre por el equipo.",
            72.0,
            113.0,
            10.0,
            400.0,
            false,
        );
        let bloques = bloques_r10(&[l1, l2], 10.0);
        assert!(es_lista_bloque(&bloques[0].0));
        assert_eq!(estilo_bloque(&bloques[0].0), Estilo::Normal);
        // El número lo genera Word (el ítem continúa con su cuerpo,
        // comportamiento existente de lista); lo que importa es que
        // no subió a Heading ni conservó el número como texto.
        assert!(texto_bloque(&bloques[0].0).starts_with("Revisar el informe"));
        assert!(!texto_bloque(&bloques[0].0).starts_with("2. "));
    }

    #[test]
    fn r119_sangria_de_lista_medida_y_nunca_centrada() {
        // (v0.84, R119) Marcador en 56,8 y texto en 74,8 con
        // margen 53: sangría de texto 21,8 y colgante 18 medidos,
        // no la numeración fija (36/18) que corría todo 18 pt.
        let l1 = linea_lista(
            vec![
                frag_lista("1.", 56.8, 100.0, 11.0, 12.0),
                frag_lista("Primer ítem de la lista", 74.8, 100.0, 11.0, 200.0),
            ],
            100.0,
            11.0,
        );
        let l2 = linea_lista(
            vec![
                frag_lista("2.", 56.8, 114.0, 11.0, 12.0),
                frag_lista("Segundo ítem de la lista", 74.8, 114.0, 11.0, 200.0),
            ],
            114.0,
            11.0,
        );
        let bloques = bloques_r10(&[l1, l2], 11.0);
        let lista = lista_de(&bloques[0].0).expect("ítem de lista");
        assert!((lista.sangria_texto_pt - 21.8).abs() < 0.01, "{lista:?}");
        assert!((lista.colgante_pt - 18.0).abs() < 0.01, "{lista:?}");
        assert!(!es_centrado(&bloques[0].0).0);
    }

    #[test]
    fn r120_justificado_y_francesa_medidos() {
        // (v0.84, R120) Cuatro renglones con borde derecho común
        // y última corta: justificado. Referencia con
        // continuación sangrada 15,4: colgante medido.
        let lineas: Vec<Linea> = (0..4)
            .map(|i| {
                linea_frag(
                    "texto de cuerpo que llena el renglón completo",
                    53.0,
                    100.0 + 13.0 * i as f32,
                    10.0,
                    if i < 3 { 460.0 } else { 200.0 },
                    false,
                )
            })
            .collect();
        let bloques = bloques_r10(&lineas, 10.0);
        match &bloques[0].0 {
            Bloque::Parrafo { justificado, .. } => assert!(*justificado),
            _ => panic!("se esperaba párrafo"),
        }
        let refs = vec![
            linea_frag("[1]Autor Uno, Título largo de la obra", 63.0, 100.0, 9.0, 230.0, false),
            linea_frag("continuación de la referencia citada", 78.4, 111.0, 9.0, 214.6, false),
            linea_frag("cierre corto.", 78.4, 122.0, 9.0, 80.0, false),
        ];
        let bloques = bloques_r10(&refs, 9.0);
        match &bloques[0].0 {
            Bloque::Parrafo {
                justificado,
                colgante_pt,
                ..
            } => {
                assert!(*justificado);
                assert!((*colgante_pt - 15.4).abs() < 0.01, "{colgante_pt}");
            }
            _ => panic!("se esperaba párrafo"),
        }
    }

    fn alineacion_r144(b: &Bloque) -> (bool, bool) {
        match b {
            Bloque::Parrafo {
                centrado,
                justificado,
                ..
            } => (*centrado, *justificado),
            _ => panic!("se esperaba párrafo"),
        }
    }

    #[test]
    fn r144_justificado_sin_ultima_corta_no_es_centrado() {
        // (v0.93, R144) Cuatro líneas que llenan el área [53, 561]
        // sin última corta: su centro es el del área (307) y antes
        // salían centradas; con bordes alineados es justificado.
        let lineas: Vec<Linea> = (0..4)
            .map(|i| {
                linea_frag(
                    "texto de cuerpo que llena el renglón completo",
                    53.0,
                    100.0 + 13.0 * i as f32,
                    10.0,
                    508.0,
                    false,
                )
            })
            .collect();
        let bloques = bloques_r10(&lineas, 10.0);
        assert_eq!(alineacion_r144(&bloques[0].0), (false, true));
        // Con última corta sigue justificado (el caso clásico).
        let lineas: Vec<Linea> = (0..4)
            .map(|i| {
                linea_frag(
                    "texto de cuerpo que llena el renglón completo",
                    53.0,
                    100.0 + 13.0 * i as f32,
                    10.0,
                    if i < 3 { 508.0 } else { 200.0 },
                    false,
                )
            })
            .collect();
        let bloques = bloques_r10(&lineas, 10.0);
        assert_eq!(alineacion_r144(&bloques[0].0), (false, true));
        // Tres líneas llenas también: ya no se exigen cuatro.
        let bloques = bloques_r10(&lineas[..3], 10.0);
        assert_eq!(alineacion_r144(&bloques[0].0), (false, true));
        // Control: tres líneas con última corta son solo dos líneas
        // llenas; la coincidencia de borde puede ser azar de un
        // texto a la izquierda y no basta (umbral de R120).
        let lineas = vec![
            linea_frag("texto de cuerpo que llena el renglón completo", 53.0, 100.0, 10.0, 508.0, false),
            linea_frag("texto de cuerpo que llena el renglón completo", 53.0, 113.0, 10.0, 508.0, false),
            linea_frag("cierre corto.", 53.0, 126.0, 10.0, 200.0, false),
        ];
        let bloques = bloques_r10(&lineas, 10.0);
        assert_eq!(alineacion_r144(&bloques[0].0), (false, false));
    }

    #[test]
    fn r144_centrado_real_e_izquierda_no_son_justificado() {
        // Centrado real: anchos distintos, márgenes simétricos
        // sobre el centro del área (307), x0 variable.
        let lineas = vec![
            linea_frag("primera línea centrada del bloque", 157.0, 100.0, 10.0, 300.0, false),
            linea_frag("segunda más corta", 207.0, 113.0, 10.0, 200.0, false),
            linea_frag("tercera línea del bloque centrado", 177.0, 126.0, 10.0, 260.0, false),
        ];
        let bloques = bloques_r10(&lineas, 10.0);
        assert_eq!(alineacion_r144(&bloques[0].0), (true, false));
        // Verso centrado de igual ancho: bordes alineados pero
        // márgenes reales simétricos (104 pt a cada lado) y sin
        // estiramiento: centrado, no justificado.
        let lineas: Vec<Linea> = (0..3)
            .map(|i| {
                linea_frag(
                    "verso del mismo ancho siempre",
                    157.0,
                    100.0 + 13.0 * i as f32,
                    10.0,
                    300.0,
                    false,
                )
            })
            .collect();
        let bloques = bloques_r10(&lineas, 10.0);
        assert_eq!(alineacion_r144(&bloques[0].0), (true, false));
        // A la izquierda: borde izquierdo común, derecho variable.
        let lineas = vec![
            linea_frag("texto a la izquierda que casi llena", 53.0, 100.0, 10.0, 460.0, false),
            linea_frag("segunda línea también a la izquierda", 53.0, 113.0, 10.0, 430.0, false),
            linea_frag("tercera línea del párrafo izquierdo", 53.0, 126.0, 10.0, 470.0, false),
            linea_frag("cierre corto.", 53.0, 139.0, 10.0, 120.0, false),
        ];
        let bloques = bloques_r10(&lineas, 10.0);
        assert_eq!(alineacion_r144(&bloques[0].0), (false, false));
    }

    #[test]
    fn r144_dos_lineas_justificado_solo_con_estiramiento() {
        // Dos líneas llenas con espacios estirados (huecos de 8 pt
        // a cuerpo 10): justificado. Sin estiramiento ni llenado
        // del área, dos líneas de igual ancho no bastan.
        let linea_palabras = |y: f32, hueco: f32| {
            let mut frags = Vec::new();
            let mut x = 53.0;
            for _ in 0..7 {
                frags.push(frag_lista("palabra", x, y, 10.0, 64.0));
                x += 64.0 + hueco;
            }
            // Última palabra hasta el borde derecho común (561).
            frags.push(frag_lista("cierre", x, y, 10.0, 561.0 - x));
            Linea {
                fragmentos: frags,
                x: 53.0,
                y,
                tamano: 10.0,
                capitular: None,
            }
        };
        let bloques = bloques_r10(&[linea_palabras(100.0, 8.0), linea_palabras(113.0, 8.0)], 10.0);
        assert_eq!(alineacion_r144(&bloques[0].0), (false, true));
        // Control: dos líneas iguales sin estiramiento y sin
        // llenar el área (borde derecho en 513, holgura 48).
        let lineas = vec![
            linea_frag("texto de cuerpo que llena el renglón", 53.0, 100.0, 10.0, 460.0, false),
            linea_frag("texto de cuerpo que llena el renglón", 53.0, 113.0, 10.0, 460.0, false),
        ];
        let bloques = bloques_r10(&lineas, 10.0);
        assert_eq!(alineacion_r144(&bloques[0].0), (false, false));
    }

    #[test]
    fn r18_referencias_se_agrupan_con_estilo_referencia() {
        // (v0.61, R18) Dos entradas de bibliografía en una columna:
        // «[1]…» + continuación sangrada (x 78,4 frente a 63,0) y
        // «[2]…» + continuación. Antes la fusión normal no unía la
        // continuación (15,4 pt > 10) y cada renglón salía como
        // párrafo propio; ahora son 2 párrafos, cada entrada uno,
        // con estilo Referencia (sangría francesa).
        let l1 = linea_frag(
            "[1]Josh Achiam, Steven Adler, Sandhini Agarwal",
            63.0,
            100.0,
            9.0,
            230.0,
            false,
        );
        let l2 = linea_frag(
            "mad, Ilge Akkaya, Florencia Leoni Aleman",
            78.4,
            111.0,
            9.0,
            215.0,
            false,
        );
        let l3 = linea_frag("[2]Open AI. Hello gpt 4o, 2024.", 63.0, 122.0, 9.0, 180.0, false);
        let l4 = linea_frag("Accessed July 24, 2024.", 78.4, 133.0, 9.0, 140.0, false);
        let bloques = bloques_r10(&[l1, l2, l3, l4], 9.0);
        assert_eq!(bloques.len(), 2);
        assert_eq!(estilo_bloque(&bloques[0].0), Estilo::Referencia);
        assert_eq!(
            texto_bloque(&bloques[0].0),
            "[1]Josh Achiam, Steven Adler, Sandhini Agarwal mad, Ilge Akkaya, Florencia Leoni Aleman"
        );
        assert_eq!(estilo_bloque(&bloques[1].0), Estilo::Referencia);
        assert_eq!(
            texto_bloque(&bloques[1].0),
            "[2]Open AI. Hello gpt 4o, 2024. Accessed July 24, 2024."
        );
    }

    #[test]
    fn titulo_suelto_sin_numero_no_se_funde_con_el_cuerpo() {
        // (v0.60, R10) (b) «Análisis por región» 13 pt negrita +
        // cuerpo 11 pt misma x: 2 bloques, el título Heading.
        let l1 = linea_frag("Análisis por región", 72.0, 100.0, 13.0, 150.0, true);
        let l2 = linea_frag(
            "La región norte concentró el mayor crecimiento gracias a la campaña.",
            72.0,
            119.7,
            11.0,
            400.0,
            false,
        );
        let bloques = bloques_r10(&[l1, l2], 11.0);
        assert_eq!(bloques.len(), 2);
        assert_eq!(estilo_bloque(&bloques[0].0), Estilo::Titulo2);
        assert!(!es_lista_bloque(&bloques[0].0));
        assert_eq!(estilo_bloque(&bloques[1].0), Estilo::Normal);
    }

    #[test]
    fn item_de_cuerpo_en_negrita_si_se_funde_con_su_continuacion() {
        // (v0.60, R10) (c) Negativo: ítem 11 pt negrita +
        // continuación 11 pt regular misma x → 1 bloque Normal.
        // El +1,5 pt sobre el cuerpo no se cumple (11 < 12,5).
        let l1 = linea_frag("1. Primer punto del tema", 72.0, 100.0, 11.0, 180.0, true);
        let l2 = linea_frag(
            "continuación del mismo punto en el renglón siguiente.",
            72.0,
            113.2,
            11.0,
            400.0,
            false,
        );
        let bloques = bloques_r10(&[l1, l2], 11.0);
        assert_eq!(bloques.len(), 1);
        assert_eq!(estilo_bloque(&bloques[0].0), Estilo::Normal);
    }

    #[test]
    fn titulo_envuelto_en_dos_lineas_no_se_funde_con_el_cuerpo() {
        // (v0.60, R10) (d) Negativo: título envuelto en 2 líneas
        // negrita del mismo tamaño + cuerpo → el título es 1 bloque
        // Heading y el cuerpo va aparte.
        let l1 = linea_frag("Análisis por región", 72.0, 100.0, 13.0, 150.0, true);
        let l2 = linea_frag("en el norte del país", 72.0, 113.0, 13.0, 150.0, true);
        let l3 = linea_frag(
            "La región norte concentró el mayor crecimiento gracias a la campaña.",
            72.0,
            126.0,
            11.0,
            400.0,
            false,
        );
        let bloques = bloques_r10(&[l1, l2, l3], 11.0);
        assert_eq!(bloques.len(), 2);
        assert_eq!(estilo_bloque(&bloques[0].0), Estilo::Titulo2);
        assert_eq!(
            texto_bloque(&bloques[0].0),
            "Análisis por región en el norte del país"
        );
        assert_eq!(estilo_bloque(&bloques[1].0), Estilo::Normal);
    }

    #[test]
    fn rotulo_derecha_envuelto_hereda_la_alineacion() {
        // Padrón: «PADRÓN ACTUALIZADO» / «AL 31/05/23» son dos
        // renglones de la misma etiqueta. El primero se alinea a la
        // derecha por el borde del área (termina a 8.5 pt); el
        // segundo termina a 32.9 pt y por sí solo no se alinearía:
        // hereda la alineación del primero con la sangría exacta
        // (área derecha 771.0 − x1 738.1 = 32.9 pt). Entre los dos
        // va «PADRÓN OFICIAL» (centrado, otro tamaño): no cancela
        // la herencia.
        let l1 = linea_frag("PADRÓN ACTUALIZADO", 659.8, 180.6, 10.4, 102.7, true);
        let l2 = linea_frag("PADRÓN OFICIAL", 363.6, 190.4, 12.0, 132.8, true);
        let l3 = linea_frag("AL 31/05/23", 684.4, 194.6, 10.4, 53.7, true);
        let mut estado = EstadoListas {
            ultimo_tipo: None,
            ultimo_comp: Vec::new(),
            ultimos_nivel: [None; 3],
            primeros: [None; 3],
            siguiente_num_id: 2,
            ultimo_num_id_vineta: 0,
            vinetas_nivel: [None; 9],
            x_base: 0.0,
        };
        let mut muestras_paso = Vec::new();
        let mut muestras_despues = Vec::new();
        let mut muestras_despues_lista = Vec::new();
        let mut primera_info = None;
        let bloques = lineas_a_parrafos(
            &[l1, l2, l3],
            &mut estado,
            &mut muestras_paso,
            &mut muestras_despues,
            &mut muestras_despues_lista,
            &mut primera_info,
            None,
            396.0,
            1.2,
            0.0,
            &[],
            &[],
            &[],
            (72.0, 21.0, 72.0, 36.5),
            &Config::default(),
            0.0,
        );
        assert_eq!(bloques.len(), 3, "tres renglones, tres párrafos");
        let (_, _, der1, derecha1) = es_centrado(&bloques[0].0);
        assert!(derecha1, "el primer renglón va a la derecha");
        let der1 = der1.expect("sangría derecha del primero");
        assert!((der1 - 8.5).abs() < 0.5, "sangría derecha {der1}");
        let (centrado2, _, _, derecha2) = es_centrado(&bloques[1].0);
        assert!(centrado2, "el título central va centrado");
        assert!(!derecha2, "el título central no es derecha");
        let (centrado3, _, der3, derecha3) = es_centrado(&bloques[2].0);
        assert!(!centrado3, "el segundo renglón no es centrado");
        assert!(derecha3, "el segundo renglón hereda la derecha");
        let der3 = der3.expect("sangría derecha del segundo renglón");
        assert!((der3 - 32.9).abs() < 0.5, "sangría derecha {der3}");
    }

    #[test]
    fn titulo_de_tabla_envuelto_si_se_une() {
        // 268346: un título de tabla en dos renglones con 7 palabras
        // juntas SÍ es un título envuelto (como el Cosmos): se une
        // en un solo Heading 2. Lo que lo distingue del cuerpo es el
        // tope de 8 palabras y el mismo tamaño.
        let l1 = linea_frag(
            "No. 1017. Retail Trade—Establishments:",
            100.0,
            100.0,
            8.0,
            200.0,
            true,
        );
        let l2 = linea_frag("1998 and 1999", 130.0, 110.0, 8.0, 90.0, true);
        let mut estado = EstadoListas {
            ultimo_tipo: None,
            ultimo_comp: Vec::new(),
            ultimos_nivel: [None; 3],
            primeros: [None; 3],
            siguiente_num_id: 2,
            ultimo_num_id_vineta: 0,
            vinetas_nivel: [None; 9],
            x_base: 0.0,
        };
        let mut muestras_paso = Vec::new();
        let mut muestras_despues = Vec::new();
        let mut muestras_despues_lista = Vec::new();
        let mut primera_info = None;
        let bloques = lineas_a_parrafos(
            &[l1, l2],
            &mut estado,
            &mut muestras_paso,
            &mut muestras_despues,
            &mut muestras_despues_lista,
            &mut primera_info,
            None,
            306.0,
            1.2,
            0.0,
            &[],
            &[],
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &Config::default(),
            6.5,
        );
        assert_eq!(bloques.len(), 1);
        assert_eq!(
            texto_bloque(&bloques[0].0),
            "No. 1017. Retail Trade—Establishments: 1998 and 1999"
        );
        assert_eq!(
            match &bloques[0].0 {
                Bloque::Parrafo { estilo, .. } => *estilo,
                _ => Estilo::Normal,
            },
            Estilo::Titulo2
        );
    }

    #[test]
    fn micro_texto_de_tabla_se_despromociona() {
        // 'mg /L' a 5,5 pt, 'Foot Candles' a 5 pt e 'Index Value' a
        // 4,5 pt (UMURF): micro-texto de tabla, no títulos.
        for (texto, tam) in [
            ("mg /L mg /L", 5.5),
            ("Foot Candles", 5.0),
            ("Index Value", 4.5),
        ] {
            let mut bloques = vec![parrafo_simple(texto, Estilo::Titulo2, 100.0, tam)];
            // El título de 5,5 pt lleva sus corridas en negrita, como
            // en el PDF.
            if let Bloque::Parrafo { corridas, .. } = &mut bloques[0].0 {
                for c in corridas.iter_mut() {
                    c.negrita = true;
                }
            }
            assert_eq!(despromocionar_fragmentos(&mut bloques), 1, "texto={}", texto);
            assert_eq!(
                match &bloques[0].0 {
                    Bloque::Parrafo { estilo, .. } => *estilo,
                    _ => Estilo::Titulo2,
                },
                Estilo::Normal
            );
        }
        // Un título real corto a tamaño de cuerpo no se toca.
        let mut bloques = vec![parrafo_simple("Results", Estilo::Titulo2, 100.0, 12.0)];
        assert_eq!(despromocionar_fragmentos(&mut bloques), 0);
    }

    #[test]
    fn linea_solo_matematica_se_despromociona() {
        // 'L = 0.01L' y '(D , N) + L (D , D )' no traen ninguna
        // palabra: son fórmula, no título.
        for texto in ["L = 0.01L", "(D , N) + L (D , D ) + L (N, N )", "ˆ ˆ"] {
            let mut bloques = vec![parrafo_simple(texto, Estilo::Titulo2, 100.0, 10.0)];
            assert_eq!(despromocionar_fragmentos(&mut bloques), 1, "texto={}", texto);
        }
        // Con palabras no se toca ('Model 1' es encabezado de tabla,
        // fuera de esta regla; 'Results' es título real).
        for texto in ["Model 1", "Results", "La pista"] {
            let mut bloques = vec![parrafo_simple(texto, Estilo::Titulo2, 100.0, 10.0)];
            assert_eq!(despromocionar_fragmentos(&mut bloques), 0, "texto={}", texto);
        }
    }

    #[test]
    fn filas_de_tabla_consecutivas_se_funden_en_un_parrafo() {
        // 268346: tres filas seguidas a tamaño de cuerpo en negrita,
        // con números y guía de puntos, se funden en un solo párrafo
        // Normal (a 10 pt no las caza el micro-texto: es la racha la
        // que las delata).
        let fila = |texto: &str, tam: f32| {
            let mut b = parrafo_simple(texto, Estilo::Titulo2, 100.0, tam);
            if let Bloque::Parrafo { corridas, .. } = &mut b.0 {
                for c in corridas.iter_mut() {
                    c.negrita = true;
                }
            }
            b
        };
        let mut bloques = vec![
            fila("1999-2000", 10.0),
            fila("2000 2001 2002 2001 2002", 10.0),
            fila("Retail trade, total 1 ..................... 44,784 73,926 110,748 65.1 49.8", 10.0),
        ];
        assert_eq!(despromocionar_fragmentos(&mut bloques), 1);
        assert_eq!(bloques.len(), 1);
        assert_eq!(
            match &bloques[0].0 {
                Bloque::Parrafo { estilo, .. } => *estilo,
                _ => Estilo::Titulo2,
            },
            Estilo::Normal
        );
        let texto = texto_bloque(&bloques[0].0);
        assert!(texto.contains("1999-2000"), "texto={}", texto);
        assert!(texto.contains("44,784"), "texto={}", texto);
        // Dos filas con palabras no bastan para la racha (y no las
        // caza (a) ni (b)): se quedan como estaban.
        let mut bloques = vec![
            fila("Retail trade total", 10.0),
            fila("Electronic shopping total", 10.0),
        ];
        assert_eq!(despromocionar_fragmentos(&mut bloques), 0);
        let mut bloques = vec![
            parrafo_simple("4.1 Zero-shot Generalization", Estilo::Titulo2, 100.0, 11.0),
            parrafo_simple("4.2 Applications", Estilo::Titulo2, 112.0, 11.0),
            parrafo_simple("5 CONCLUSION", Estilo::Titulo2, 124.0, 11.0),
        ];
        assert_eq!(despromocionar_fragmentos(&mut bloques), 0);
        // A 6 pt la racha también se funde (la fusión va antes que
        // el micro-texto: una fila de puros números cumpliría (b) y
        // rompería la racha). Dos filas no bastan para la racha y
        // cada una se despromociona por su cuenta vía (a).
        let mut bloques = vec![
            fila("1999-2000", 6.0),
            fila("2000 2001 2002 2001 2002", 6.0),
            fila("Retail trade, total 1 ..................... 44,784 73,926 110,748 65.1 49.8", 6.0),
        ];
        assert_eq!(despromocionar_fragmentos(&mut bloques), 1);
        assert_eq!(bloques.len(), 1);
        let mut bloques = vec![fila("1999-2000", 6.0), fila("2000 2001 2002 2001 2002", 6.0)];
        assert_eq!(despromocionar_fragmentos(&mut bloques), 2);
        assert_eq!(bloques.len(), 2);
    }

    #[test]
    fn lista_de_dos_columnas_da_un_item_por_nombre_y_el_intro_queda_fuera() {
        // La página «Autores» del Cosmos, reducida: título, párrafo
        // introductorio (2 líneas) y 2 filas de lista en 2 columnas.
        // Sin el partido multisegmento salían 2 ítems con dos nombres
        // cada uno («Antxón Alberdi (coord.) • Martín Guerrero»);
        // con él salen 4 ítems de un nombre y el intro es un párrafo
        // normal antes de la lista, no parte de ella.
        let config = Config::default();
        let lineas = vec![
            linea_lista(vec![frag_lista("Autores", 231.0, 200.0, 18.0, 97.0)], 200.0, 18.0),
            linea_lista(
                vec![
                    frag_lista("En", 230.0, 264.0, 10.29, 14.0),
                    frag_lista("este", 247.0, 264.0, 10.29, 18.0),
                    frag_lista("volumen", 268.0, 264.0, 10.29, 34.0),
                ],
                264.0,
                10.29,
            ),
            linea_lista(
                vec![
                    frag_lista("de", 230.0, 276.0, 10.29, 10.0),
                    frag_lista("Andalucía", 243.0, 276.0, 10.29, 40.0),
                    frag_lista("(IAA,", 286.0, 276.0, 10.29, 22.0),
                    frag_lista("CSIC):", 311.0, 276.0, 10.29, 28.0),
                ],
                276.0,
                10.29,
            ),
            linea_lista(
                vec![
                    frag_lista("•", 230.0, 316.0, 10.29, 4.0),
                    frag_lista("Antxón", 239.0, 316.0, 10.29, 30.0),
                    frag_lista("Alberdi", 271.0, 316.0, 10.29, 30.0),
                    frag_lista("(coord.)", 303.0, 316.0, 10.29, 32.0),
                    frag_lista("•", 407.0, 316.0, 10.29, 4.0),
                    frag_lista("Martín", 415.0, 316.0, 10.29, 28.0),
                    frag_lista("Guerrero", 446.0, 316.0, 10.29, 37.0),
                ],
                316.0,
                10.29,
            ),
            linea_lista(
                vec![
                    frag_lista("•", 230.0, 328.0, 10.29, 4.0),
                    frag_lista("Silbia", 239.0, 328.0, 10.29, 23.0),
                    frag_lista("López", 264.0, 328.0, 10.29, 24.0),
                    frag_lista("de", 290.0, 328.0, 10.29, 9.0),
                    frag_lista("Lacalle", 302.0, 328.0, 10.29, 28.0),
                    frag_lista("•", 407.0, 328.0, 10.29, 4.0),
                    frag_lista("Miguel", 415.0, 328.0, 10.29, 28.0),
                    frag_lista("Ángel", 447.0, 328.0, 10.29, 23.0),
                    frag_lista("Pérez-Torres", 473.0, 328.0, 10.29, 50.0),
                ],
                328.0,
                10.29,
            ),
        ];
        let mut estado = EstadoListas::default();
        estado.siguiente_num_id = 2;
        let mut muestras_paso = Vec::new();
        let mut muestras_despues = Vec::new();
        let mut muestras_despues_lista = Vec::new();
        let mut primera_info = None;
        let bloques = lineas_a_parrafos(
            &lineas,
            &mut estado,
            &mut muestras_paso,
            &mut muestras_despues,
            &mut muestras_despues_lista,
            &mut primera_info,
            None,
            306.0,
            1.25,
            0.0,
            &[],
            &[],
            &[],
            (72.0, 72.0, 72.0, 72.0),
            &config,
            10.29,
        );
        let textos: Vec<String> = bloques.iter().map(|(b, _)| texto_bloque(b)).collect();
        assert_eq!(
            textos,
            vec![
                "Autores",
                "En este volumen de Andalucía (IAA, CSIC):",
                "Antxón Alberdi (coord.)",
                "Martín Guerrero",
                "Silbia López de Lacalle",
                "Miguel Ángel Pérez-Torres",
            ],
            "título + intro (sus 2 líneas, en un solo párrafo) + 4 ítems: {:?}",
            textos
        );
        // El intro es un párrafo normal (sin lista) y los 4 ítems
        // son viñetas del mismo grupo (numId 1).
        let es_lista = |b: &Bloque| match b {
            Bloque::Parrafo { lista, .. } => lista.is_some(),
            _ => false,
        };
        assert!(!es_lista(&bloques[1].0), "el intro no es lista");
        for (b, _) in bloques.iter().skip(2) {
            assert!(es_lista(b), "cada nombre es un ítem: {}", texto_bloque(b));
        }
    }

    /// Geometría del padrón para los tests de centrado: página
    /// Tabloid 792 pt, centro 396; márgenes (72, 21, 72, 36.5) →
    /// área [36.5, 771.0], centro 403.75.
    fn parrafo_centrado(lineas: &[Linea]) -> Bloque {
        parrafo_de_lineas(
            lineas,
            None,
            396.0,
            &[],
            &[],
            &[],
            (72.0, 21.0, 72.0, 36.5),
            &Config::default(),
            0.0,
        )
    }

    fn es_centrado(b: &Bloque) -> (bool, Option<f32>, Option<f32>, bool) {
        match b {
            Bloque::Parrafo {
                centrado,
                sangria_izquierda_pt,
                sangria_derecha_pt,
                alineacion_derecha,
                ..
            } => (
                *centrado,
                *sangria_izquierda_pt,
                *sangria_derecha_pt,
                *alineacion_derecha,
            ),
            _ => (false, None, None, false),
        }
    }

    #[test]
    fn titulo_centrado_en_area_asimetrica() {
        // «PADRÓN OFICIAL»: centro 430.0, a 26.5 pt del centro del
        // área (403.75) y a 34 pt del de la página (396): la regla
        // de página no lo centraba y salía a la izquierda sin jc.
        // La regla de área lo centra con sangría izquierda exacta
        // (2×26.25 ≈ 52.5 pt) para que el centro renderizado sea 430.
        let l = linea_frag("PADRÓN OFICIAL", 363.6, 190.4, 12.0, 132.8, true);
        let b = parrafo_centrado(&[l]);
        let (centrado, izq, der, derecha) = es_centrado(&b);
        assert!(centrado, "el título va centrado");
        assert!(!derecha, "no es alineación a la derecha");
        let izq = izq.expect("sangría izquierda del centrado");
        assert!((izq - 52.5).abs() < 0.5, "sangría izquierda {izq}");
        assert!(der.is_none(), "sin sangría derecha");
    }

    #[test]
    fn r21_vineta_ancha_en_columna_no_se_centra_en_la_mitad() {
        // (v0.61, R21) La viñeta «Page Diversity» del OmniDocBench:
        // 3 renglones que llenan su columna (91% de la mitad) con
        // centros a ≤8 pt del centro de la mitad izquierda. Con el
        // tope viejo (92%) se centraba en la mitad y la sangría
        // (media página) era mayor que la columna: w:right="4950".
        // Ni por ancho (91% > 80%) ni por ser lista se centra.
        let l1 = linea_frag("Page Diversity. We sourced document pages from a va-", 52.75, 300.0, 10.0, 327.0, false);
        let l2 = linea_frag("riety of origins to ensure a wide range of document", 66.97, 312.0, 10.0, 312.78, false);
        let l3 = linea_frag("types.", 66.97, 324.0, 10.0, 300.0, false);
        let b = parrafo_de_lineas(
            &[l1, l2, l3],
            Some(Lista { num_id: 1, nivel: 0, inicios: [None, None, None], sangria_texto_pt: -1.0, colgante_pt: -1.0, vineta: None }),
            396.0,
            &[],
            &[],
            &[],
            (72.0, 21.0, 72.0, 36.5),
            &Config::default(),
            0.0,
        );
        let (centrado, _, der, _) = es_centrado(&b);
        assert!(!centrado, "la viñeta ancha no se centra en la mitad");
        assert!(der.is_none(), "sin sangría derecha imposible");
    }

    #[test]
    fn r21_cuerpo_ancho_sin_lista_tampoco_se_centra_en_la_mitad() {
        // (v0.61, R21) El mismo bloque sin lista: el tope del 80%
        // solo ya lo deja fuera (91% de la mitad). El cuerpo a dos
        // columnas no es un bloque centrado en la mitad.
        let l1 = linea_frag("Page Diversity. We sourced document pages from a va-", 52.75, 300.0, 10.0, 327.0, false);
        let l2 = linea_frag("riety of origins to ensure a wide range of document", 66.97, 312.0, 10.0, 312.78, false);
        let l3 = linea_frag("types.", 66.97, 324.0, 10.0, 300.0, false);
        let b = parrafo_centrado(&[l1, l2, l3]);
        let (centrado, _, der, _) = es_centrado(&b);
        assert!(!centrado, "el cuerpo ancho no se centra en la mitad");
        assert!(der.is_none(), "sin sangría derecha imposible");
    }

    #[test]
    fn r21_vineta_estrecha_tampoco_se_centra_en_la_mitad() {
        // (v0.61, R21) Un ítem de lista corto y centrado en la mitad
        // (50% de su ancho) tampoco se centra: un ítem de lista es
        // cuerpo, nunca un bloque de firmas. Sin la exclusión de
        // lista, este caso sí se centraba (una línea, ≤92%).
        let l = linea_frag("Nota corta.", 126.25, 300.0, 10.0, 180.0, false);
        let b = parrafo_de_lineas(
            std::slice::from_ref(&l),
            Some(Lista { num_id: 1, nivel: 0, inicios: [None, None, None], sangria_texto_pt: -1.0, colgante_pt: -1.0, vineta: None }),
            396.0,
            &[],
            &[],
            &[],
            (72.0, 21.0, 72.0, 36.5),
            &Config::default(),
            0.0,
        );
        let (centrado, _, der, _) = es_centrado(&b);
        assert!(!centrado, "la viñeta estrecha no se centra en la mitad");
        assert!(der.is_none(), "sin sangría derecha");
    }

    #[test]
    fn bloque_centrado_en_la_mitad_izquierda() {
        // Firma izquierda del cierre: centro 212.15, a 4.1 pt del
        // centro de la mitad izquierda (216.25). Se centra en esa
        // mitad (sangría derecha = área derecha − centro de página).
        let l = linea_frag("LIC. MARÍA DE LOURDES ZEA ROSALES", 86.2, 602.2, 13.0, 251.9, true);
        let b = parrafo_centrado(&[l]);
        let (centrado, izq, der, derecha) = es_centrado(&b);
        assert!(centrado, "la firma va centrada en su mitad");
        assert!(!derecha, "no es alineación a la derecha");
        assert!(izq.is_none(), "sin sangría izquierda");
        let der = der.expect("sangría derecha de la mitad");
        assert!((der - 375.0).abs() < 0.5, "sangría derecha {der}");
    }

    #[test]
    fn cuerpo_largo_no_se_centra() {
        // Renglón de cuerpo casi a todo lo ancho (x 36.5, 700 pt):
        // su centro está a 17 pt del centro del área, pero su ancho
        // supera el 70% del área: no se centra.
        let l = linea_frag("Cuerpo largo del documento que llena casi todo el ancho.", 36.5, 300.0, 11.0, 700.0, false);
        let b = parrafo_centrado(&[l]);
        let (centrado, _, _, _) = es_centrado(&b);
        assert!(!centrado, "el cuerpo no se centra");
    }

    #[test]
    fn roles_del_cierre_se_centran_con_sangria_exacta() {
        // (v0.46, R3) Los roles del cierre en UNA sola línea (dos
        // bloques laterales en el PDF, una sola línea): centro 390,55,
        // a 13,2 pt del centro del área (403,75) y 666 pt de ancho.
        // Antes se juzgaba contra el centro de la página (396, a 5,4
        // pt) y salía jc=center sin sangría, renderizando a 403,75.
        // Ahora se centra con sangría derecha exacta 2×13,2 = 26,4 pt.
        let linea = Linea {
            fragmentos: vec![
                frag_linea(
                    "SECRETARIA DE ORGANIZACIÓN ADMINISTRATIVA",
                    57.6,
                    621.0,
                    13.0,
                    321.7,
                    true,
                ),
                frag_linea(
                    "SECRETARIO DE ORGANIZACIÓN ACADÉMICA",
                    432.4,
                    621.0,
                    13.0,
                    291.1,
                    true,
                ),
            ],
            x: 57.6,
            y: 621.0,
            tamano: 13.0,
            capitular: None,
        };
        let b = parrafo_centrado(&[linea]);
        let (centrado, izq, der, derecha) = es_centrado(&b);
        assert!(centrado, "los roles van centrados");
        assert!(!derecha, "no es alineación a la derecha");
        assert!(izq.is_none(), "sin sangría izquierda");
        let der = der.expect("sangría derecha del centrado");
        assert!((der - 26.4).abs() < 0.5, "sangría derecha {der}");
    }

    #[test]
    fn nombres_del_cierre_siguen_centrados_sin_sangria() {
        // La línea de nombres (centro 402,55) está a 1,2 pt del
        // centro del área (403,75): jc=center sin sangría, como antes.
        let linea = Linea {
            fragmentos: vec![
                frag_linea(
                    "LIC. MARÍA DE LOURDES ZEA ROSALES",
                    86.2,
                    602.0,
                    13.0,
                    251.9,
                    true,
                ),
                frag_linea(
                    "GUSTAVO ALFONSO RODRÍGUEZ MARTÍNEZ",
                    438.0,
                    602.0,
                    13.0,
                    280.9,
                    true,
                ),
            ],
            x: 86.2,
            y: 602.0,
            tamano: 13.0,
            capitular: None,
        };
        let b = parrafo_centrado(&[linea]);
        let (centrado, izq, der, _) = es_centrado(&b);
        assert!(centrado, "los nombres van centrados");
        assert!(izq.is_none(), "sin sangría izquierda");
        assert!(der.is_none(), "sin sangría derecha");
    }

    /// Geometría del cierre del padrón (dos firmas lado a lado)
    /// para los tests del bloque compacto de dos columnas.
    fn cierre_padron() -> (Linea, Linea) {
        let nombre = Linea {
            fragmentos: vec![
                frag_linea(
                    "LIC. MARÍA DE LOURDES ZEA ROSALES",
                    86.2,
                    602.2,
                    13.0,
                    251.9,
                    true,
                ),
                frag_linea(
                    "GUSTAVO ALFONSO RODRÍGUEZ MARTÍNEZ",
                    438.0,
                    602.2,
                    13.0,
                    280.9,
                    true,
                ),
            ],
            x: 86.2,
            y: 602.2,
            tamano: 13.0,
            capitular: None,
        };
        let cargo = Linea {
            fragmentos: vec![
                frag_linea(
                    "SECRETARIA DE ORGANIZACIÓN ADMINISTRATIVA",
                    57.6,
                    621.0,
                    13.0,
                    321.7,
                    true,
                ),
                frag_linea(
                    "SECRETARIO DE ORGANIZACIÓN ACADÉMICA",
                    432.4,
                    621.0,
                    13.0,
                    291.1,
                    true,
                ),
            ],
            x: 57.6,
            y: 621.0,
            tamano: 13.0,
            capitular: None,
        };
        (nombre, cargo)
    }

    #[test]
    fn cierre_padron_dos_renglones_es_bloque_dos_columnas() {
        // (v0.48, W5) El cierre del padrón: dos renglones, dos
        // firmas lado a lado, sin hueco para firmar (un solo hueco
        // de 18,8 pt) y sin regla entre ellos. Antes se rechazaba
        // por el hueco irregular y salía como un párrafo centrado
        // con las dos firmas pegadas en una sola línea.
        let (nombre, cargo) = cierre_padron();
        let b = bloque_dos_columnas(&[nombre, cargo], 792.0, &Config::default(), &[]);
        let tabla = b.expect("el cierre es un bloque de dos columnas");
        match tabla {
            Bloque::Tabla {
                anchos_pt,
                filas,
                con_bordes,
                ..
            } => {
                assert!(!con_bordes, "sin bordes");
                assert_eq!(anchos_pt.len(), 2, "dos columnas");
                // Ancho = distancia entre centros de columna
                // (578,45 − 218,45 = 360,0).
                assert!((anchos_pt[0] - 360.0).abs() < 1.0, "ancho col {:?}", anchos_pt);
                assert!((anchos_pt[1] - 360.0).abs() < 1.0, "ancho col {:?}", anchos_pt);
                assert_eq!(filas.len(), 1, "una fila");
                assert_eq!(filas[0].len(), 2, "dos celdas");
            }
            _ => panic!("se esperaba Tabla"),
        }
    }

    #[test]
    fn tabla_dos_renglones_alineada_no_es_bloque_dos_columnas() {
        // Dos renglones de tabla, columnas alineadas a la izquierda
        // con anchos muy distintos: los centros se mueven con el
        // ancho (25 pt en la primera columna) y no es un bloque
        // centrado en su columna.
        let l1 = Linea {
            fragmentos: vec![
                frag_linea("JUAN", 100.0, 100.0, 11.0, 40.0, false),
                frag_linea("PÉREZ", 400.0, 100.0, 11.0, 50.0, false),
            ],
            x: 100.0,
            y: 100.0,
            tamano: 11.0,
            capitular: None,
        };
        let l2 = Linea {
            fragmentos: vec![
                frag_linea("ALEJANDRO", 100.0, 120.0, 11.0, 90.0, false),
                frag_linea("GONZÁLEZ", 400.0, 120.0, 11.0, 80.0, false),
            ],
            x: 100.0,
            y: 120.0,
            tamano: 11.0,
            capitular: None,
        };
        assert!(
            bloque_dos_columnas(&[l1, l2], 792.0, &Config::default(), &[]).is_none(),
            "la tabla alineada no es un bloque de firmas"
        );
    }

    #[test]
    fn cierre_con_regla_entre_renglones_no_es_bloque_dos_columnas() {
        // El mismo cierre del padrón pero con una regla horizontal
        // cruzando el canal entre los dos renglones: es una tabla
        // real con separador de filas, no un bloque de firmas.
        let (nombre, cargo) = cierre_padron();
        let reglas = vec![crate::pdf_entrada::ReglaHorizontal {
            y: 611.0,
            x0: 36.6,
            x1: 770.6,
         color: None, grosor_pt: 0.0 }];
        assert!(
            bloque_dos_columnas(&[nombre, cargo], 792.0, &Config::default(), &reglas)
                .is_none(),
            "con regla separadora no es un bloque de firmas"
        );
    }

    fn parrafos_de(lineas: &[Linea]) -> Vec<(Bloque, f32)> {
        let mut estado = EstadoListas {
            ultimo_tipo: None,
            ultimo_comp: Vec::new(),
            ultimos_nivel: [None; 3],
            primeros: [None; 3],
            siguiente_num_id: 2,
            ultimo_num_id_vineta: 0,
            vinetas_nivel: [None; 9],
            x_base: 0.0,
        };
        let mut muestras_paso = Vec::new();
        let mut muestras_despues = Vec::new();
        let mut muestras_despues_lista = Vec::new();
        let mut primera_info = None;
        lineas_a_parrafos(
            lineas,
            &mut estado,
            &mut muestras_paso,
            &mut muestras_despues,
            &mut muestras_despues_lista,
            &mut primera_info,
            None,
            396.0,
            1.2,
            0.0,
            &[],
            &[],
            &[],
            (53.0, 51.0, 53.0, 53.0),
            &Config::default(),
            15.5,
        )
    }

    fn texto_celda(c: &Celda) -> String {
        c.lineas
            .iter()
            .flat_map(|l| l.iter().map(|corr| corr.texto.as_str()))
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn cierre_padron_en_parrafos_es_bloque_dos_columnas() {
        // (v0.48, W5) El cierre llega por el flujo de párrafos, no
        // por una región de tabla: los dos renglones de firmas
        // flanqueados por líneas de un solo segmento deben salir
        // como un bloque de dos columnas sin bordes entre dos
        // párrafos, no como dos párrafos centrados pegados.
        let (nombre, cargo) = cierre_padron();
        let lineas = vec![
            linea_frag("POR EL DEPARTAMENTO DE PADRÓN", 250.0, 560.0, 13.0, 290.0, true),
            nombre,
            cargo,
            linea_frag("MARÍA SILVIA VILLEGAS NIEVES", 275.1, 733.8, 13.0, 204.3, true),
        ];
        let bloques = parrafos_de(&lineas);
        assert_eq!(bloques.len(), 3, "bloques={}", bloques.len());
        assert!(
            matches!(&bloques[0].0, Bloque::Parrafo { .. }),
            "antes: párrafo"
        );
        assert_eq!(
            texto_bloque(&bloques[0].0),
            "POR EL DEPARTAMENTO DE PADRÓN"
        );
        match &bloques[1].0 {
            Bloque::Tabla {
                anchos_pt,
                filas,
                con_bordes,
                ..
            } => {
                assert!(!con_bordes, "sin bordes");
                assert_eq!(anchos_pt.len(), 2, "dos columnas");
                assert_eq!(filas.len(), 1, "una fila");
                assert_eq!(filas[0].len(), 2, "dos celdas");
                assert!(
                    texto_celda(&filas[0][0]).contains("ZEA ROSALES"),
                    "izquierda: {}",
                    texto_celda(&filas[0][0])
                );
                assert!(
                    texto_celda(&filas[0][1]).contains("RODRÍGUEZ MARTÍNEZ"),
                    "derecha: {}",
                    texto_celda(&filas[0][1])
                );
                assert!(
                    texto_celda(&filas[0][0])
                        .contains("SECRETARIA DE ORGANIZACIÓN ADMINISTRATIVA"),
                    "cargo izquierda"
                );
                assert!(
                    texto_celda(&filas[0][1])
                        .contains("SECRETARIO DE ORGANIZACIÓN ACADÉMICA"),
                    "cargo derecha"
                );
            }
            otro => panic!("se esperaba Tabla, salió {:?}", otro),
        }
        assert!(
            matches!(&bloques[2].0, Bloque::Parrafo { .. }),
            "después: párrafo"
        );
        assert_eq!(
            texto_bloque(&bloques[2].0),
            "MARÍA SILVIA VILLEGAS NIEVES"
        );
    }

    #[test]
    fn filas_alineadas_en_parrafos_no_son_bloque_dos_columnas() {
        // Dos renglones de tabla alineados a la izquierda por el
        // flujo de párrafos: no son un bloque de firmas aunque cada
        // uno tenga dos segmentos.
        let l1 = Linea {
            fragmentos: vec![
                frag_linea("JUAN", 100.0, 100.0, 11.0, 40.0, false),
                frag_linea("PÉREZ", 400.0, 100.0, 11.0, 50.0, false),
            ],
            x: 100.0,
            y: 100.0,
            tamano: 11.0,
            capitular: None,
        };
        let l2 = Linea {
            fragmentos: vec![
                frag_linea("ALEJANDRO", 100.0, 120.0, 11.0, 90.0, false),
                frag_linea("GONZÁLEZ", 400.0, 120.0, 11.0, 80.0, false),
            ],
            x: 100.0,
            y: 120.0,
            tamano: 11.0,
            capitular: None,
        };
        let bloques = parrafos_de(&[l1, l2]);
        assert_eq!(bloques.len(), 2, "bloques={}", bloques.len());
        assert!(
            bloques.iter().all(|(b, _)| matches!(b, Bloque::Parrafo { .. })),
            "dos párrafos, ninguna tabla"
        );
    }

    #[test]
    fn linea_ancha_casi_centrada_se_rescata_sin_sangria() {
        // (v0.46, R3) Rescate del centrado plano: una línea tan
        // ancha que el centrado exacto no cabe (la sangría la
        // partiría) se centra sin sangría antes que quedarse a la
        // izquierda: centro 400, a 3,75 pt del centro del área
        // (403,75), con 720 pt de ancho (98% del área). Ni el
        // centrado de página (|400-396| = 4 > 3) ni el de área
        // (720 > 70% del área y toca el margen: 40-36,5 = 3,5 < 5)
        // ni el de mitad la recogen.
        let l = linea_frag("Línea ancha casi centrada en el área de texto.", 40.0, 300.0, 11.0, 720.0, false);
        let b = parrafo_centrado(&[l]);
        let (centrado, izq, der, derecha) = es_centrado(&b);
        assert!(centrado, "la línea ancha casi centrada se rescata");
        assert!(!derecha, "no es alineación a la derecha");
        assert!(izq.is_none(), "sin sangría izquierda");
        assert!(der.is_none(), "sin sangría derecha");
        // Control: la misma anchura 16,25 pt fuera del centro del
        // área no se rescata.
        let l2 = linea_frag("Línea ancha casi centrada en el área de texto.", 60.0, 300.0, 11.0, 720.0, false);
        let b2 = parrafo_centrado(&[l2]);
        let (centrado2, _, _, _) = es_centrado(&b2);
        assert!(!centrado2, "fuera del centro del área no se rescata");
    }

    #[test]
    fn etiqueta_derecha_por_borde_de_area() {
        // «PADRÓN ACTUALIZADO»: termina a 8.5 pt del borde derecho
        // del área (771.0 − 762.5): con la tolerancia de 6 pt no se
        // alineaba a la derecha; con 12 pt sí, con sangría exacta.
        let l = linea_frag("PADRÓN ACTUALIZADO", 659.8, 180.6, 10.4, 102.7, true);
        let b = parrafo_centrado(&[l]);
        let (centrado, _, der, derecha) = es_centrado(&b);
        assert!(!centrado, "no es centrado");
        assert!(derecha, "va alineado a la derecha");
        let der = der.expect("sangría derecha");
        assert!((der - 8.5).abs() < 0.5, "sangría derecha {der}");
    }

    #[test]
    fn hueco_hasta_imagen_topa_en_la_imagen() {
        // El hueco del diagrama del demo: frase (base 565.5) e imagen
        // (y0 575.9) antes de «Figura 1» (base 726.4).
        let bordes = vec![(57.0, 538.0, 575.9, 709.3)];
        let h = hueco_hasta_imagen(&bordes, 565.5, 726.4, 57.0, 538.0).unwrap();
        assert!((h - 10.4).abs() < 0.01, "hueco hasta la imagen {h}");
    }

    #[test]
    fn hueco_hasta_imagen_sin_imagen_no_topa() {
        let h = hueco_hasta_imagen(&[], 565.5, 726.4, 57.0, 538.0);
        assert!(h.is_none());
        let bordes = vec![(57.0, 538.0, 100.0, 200.0)];
        let h = hueco_hasta_imagen(&bordes, 565.5, 726.4, 57.0, 538.0);
        assert!(h.is_none(), "la imagen está por encima del párrafo");
    }

    #[test]
    fn hueco_hasta_imagen_ignora_otra_columna() {
        // Imagen entre medias en vertical, pero en otra columna.
        let bordes = vec![(300.0, 500.0, 575.9, 709.3)];
        let h = hueco_hasta_imagen(&bordes, 565.5, 726.4, 57.0, 250.0);
        assert!(h.is_none(), "sin solape horizontal no está entre medias");
    }

    #[test]
    fn hueco_hasta_imagen_toma_la_primera() {
        let bordes = vec![
            (57.0, 538.0, 600.0, 650.0),
            (57.0, 538.0, 575.9, 709.3),
        ];
        let h = hueco_hasta_imagen(&bordes, 565.5, 726.4, 57.0, 538.0).unwrap();
        assert!((h - 10.4).abs() < 0.01, "la primera imagen {h}");
    }
}
