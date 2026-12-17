//! Lineas (v0.36, Part B).
//!
//! Código movido sin cambios desde su módulo original; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use crate::config::Config;
use crate::pdf_entrada::Fragmento;

/// Alineación vertical de una corrida (v0.11): superíndice o
/// subíndice, detectados del operador Ts o del desplazamiento de la
/// línea base con Tm/Td.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VertAlign {
    Ninguno,
    Super,
    Sub,
}

/// Una corrida de texto con un mismo formato.
#[derive(Debug, Clone)]
pub struct Corrida {
    pub texto: String,
    pub negrita: bool,
    pub cursiva: bool,
    /// Subrayado (w:u) y tachado (w:strike): se detectan de las líneas
    /// finas dibujadas del PDF, no de un atributo del texto.
    pub subrayado: bool,
    pub tachado: bool,
    /// Superíndice/subíndice (w:vertAlign, v0.11).
    pub vert_align: VertAlign,
    /// Color de resaltado de Word (w:highlight, v0.11): el texto está
    /// cubierto por una anotación /Highlight del PDF. None = sin resaltar.
    pub resaltado: Option<String>,
    pub tamano: f32,
    /// Familia de la fuente del PDF (p. ej. "Montserrat"). Vacía si la
    /// corrida es sintética (no viene del PDF).
    pub fuente: String,
    /// Color RGB 0-255. None = color por defecto (negro).
    pub color: Option<(u8, u8, u8)>,
    /// URI si la corrida es un hipervínculo.
    pub enlace: Option<String>,
    /// Nombre del marcador interno si la corrida es un enlace interno
    /// (/GoTo, v0.15, Paquete C): "dest_N". None = no es enlace interno.
    pub enlace_interno: Option<String>,
    /// Id de nota al pie (2, 3, ...) si tras esta corrida va una referencia.
    pub nota_pie: Option<usize>,
    /// Nombre del campo AcroForm del que viene esta corrida (v0.15,
    /// Paquete C): el escritor la envuelve en un control de contenido
    /// (w:sdt) con ese nombre como etiqueta. None = texto normal.
    pub campo_formulario: Option<String>,
    /// Idioma de la corrida (/Lang del fragmento, v0.17, Paquete D),
    /// ya normalizado para Word. None = el del documento. El escritor
    /// pone w:lang solo cuando difiere del idioma del documento.
    pub lang: Option<String>,
    /// Espaciado entre letras medido (v0.77, R83): hueco uniforme
    /// extra entre caracteres de la corrida, en pt (operador Tc o
    /// tracking tipográfico de una etiqueta). 0 = normal. El
    /// escritor lo emite como w:spacing en el rPr.
    pub espaciado_letra_pt: f32,
}

/// Una línea de texto: fragmentos ordenados por x, misma línea base.
#[derive(Debug, Clone)]
pub(crate) struct Linea {
    pub(crate) fragmentos: Vec<Fragmento>,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) tamano: f32,
    /// Capitular (v0.31): Some(n) si esta línea es la primera de un
    /// párrafo con letra capitular y la letra ocupa n renglones
    /// (w:dropCap). La pone el pre-pase de capitulares de
    /// lineas_a_parrafos. None = párrafo normal.
    pub(crate) capitular: Option<u32>,
}

/// Divide el texto de un fragmento en (texto, enlace): las subcadenas con
/// forma de URL se marcan con su URI (la de la anotación si la hay).
pub(crate) fn segmentos_url<'a>(texto: &'a str, enlace: Option<&'a str>) -> Vec<(&'a str, Option<String>)> {
    let mut out: Vec<(&'a str, Option<String>)> = Vec::new();
    let mut resto = texto;
    let mut encontro_url = false;
    loop {
        let pos = ["https://", "http://", "www."]
            .iter()
            .filter_map(|p| resto.find(p))
            .min();
        match pos {
            None => {
                if !resto.is_empty() {
                    out.push((resto, None));
                }
                break;
            }
            Some(p) => {
                if p > 0 {
                    out.push((&resto[..p], None));
                }
                let url = &resto[p..];
                let mut fin = url.find(|c: char| c.is_whitespace()).unwrap_or(url.len());
                // Quita puntuación final que es del texto, no de la URL.
                while fin > 0
                    && matches!(
                        url.as_bytes()[fin - 1],
                        b'.' | b',' | b';' | b':' | b'!' | b'?' | b')'
                    )
                {
                    fin -= 1;
                }
                let url = &url[..fin];
                encontro_url = true;
                let uri = match enlace {
                    Some(u) => u.to_string(),
                    None => {
                        if url.starts_with("www.") {
                            format!("https://{}", url)
                        } else {
                            url.to_string()
                        }
                    }
                };
                out.push((url, Some(uri)));
                resto = &resto[p + fin..];
            }
        }
    }
    if !encontro_url {
        if let Some(u) = enlace {
            if !texto.is_empty() {
                return vec![(texto, Some(u.to_string()))];
            }
        }
    }
    out
}

/// Colapsa las secuencias de 2+ espacios de un texto a uno solo
/// (v0.32): el PDF hereda espacios dobles de la justificación del
/// exportador ("EVOLUCIÓN  CONVERGENTE", "cambios  producidos").
/// Solo colapsa espacios ' ' (no tabulaciones ni saltos).
pub(crate) fn colapsar_espacios(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    let mut espacios = 0usize;
    for c in texto.chars() {
        if c == ' ' {
            espacios += 1;
            if espacios == 1 {
                salida.push(' ');
            }
        } else {
            espacios = 0;
            salida.push(c);
        }
    }
    salida
}

/// Tracking medido por fragmento (v0.77, R83): una racha de
/// fragmentos de un carácter, mismo formato, con huecos uniformes
/// entre ellos (mediana 0,08–0,35× el tamaño, dispersión baja,
/// ≥4 huecos) es texto con espaciado entre letras — la etiqueta
/// de lámina «ABRAHÁN» caía 10 pt corta porque el tracking se
/// perdía. Devuelve el espaciado extra por fragmento (0 si no).
/// Guardas: prosa justificada no trae fragmentos de un carácter
/// con huecos uniformes; un hueco de TJ entre trozos de palabra
/// es de décimas, bajo el mínimo.
pub(crate) fn tracking_fragmentos(fragmentos: &[Fragmento]) -> Vec<f32> {
    let mut out = vec![0.0f32; fragmentos.len()];
    let mut i = 0;
    while i < fragmentos.len() {
        let f = &fragmentos[i];
        let es_letra = f.texto.chars().count() == 1 && !f.texto.trim().is_empty();
        if !es_letra {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < fragmentos.len() {
            let g = &fragmentos[j];
            if g.texto.chars().count() != 1
                || g.texto.trim().is_empty()
                || (g.tamano - f.tamano).abs() > 0.5
                || g.fuente != f.fuente
                || g.negrita != f.negrita
                || g.color != f.color
            {
                break;
            }
            j += 1;
        }
        // Segmentos por hueco de palabra: la etiqueta «3 · JUDÁ»
        // puede ser una racha con huecos de espacio antes de la
        // palabra con tracking; cada segmento se mide aparte.
        let mut seg_ini = i;
        for k in i + 1..=j {
            let corte = k == j
                || hueco_entre(&fragmentos[k - 1], &fragmentos[k]) > 0.4 * f.tamano;
            if !corte {
                continue;
            }
            if k - seg_ini >= 4 {
                let mut huecos: Vec<f32> = (seg_ini + 1..k)
                    .map(|m| hueco_entre(&fragmentos[m - 1], &fragmentos[m]))
                    .collect();
                huecos
                    .sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let mediana = huecos[huecos.len() / 2];
                let dispersion = huecos[huecos.len() - 1] - huecos[0];
                if mediana >= 0.08 * f.tamano
                    && mediana <= 0.35 * f.tamano
                    && dispersion <= 0.35 * mediana + 0.2
                {
                    for v in out.iter_mut().take(k).skip(seg_ini) {
                        *v = mediana;
                    }
                }
            }
            seg_ini = k;
        }
        i = j.max(i + 1);
    }
    out
}

impl Linea {
    /// Texto completo de la línea (fragmentos unidos con espacios por huecos).
    pub(crate) fn corridas(&self, config: &Config) -> Vec<Corrida> {
        // (v0.52, W1) El tracking de la línea se resta del hueco
        // antes de decidir si es un espacio (ver seguimiento_linea).
        let seguimiento = seguimiento_linea(&self.fragmentos);
        let tracking = tracking_fragmentos(&self.fragmentos);
        let mut corridas: Vec<Corrida> = Vec::new();
        for (k, frag) in self.fragmentos.iter().enumerate() {
            // Referencia a nota al pie: no emite texto, solo el marcador.
            if let Some(id) = frag.nota_pie {
                corridas.push(Corrida {
                    texto: String::new(),
                    negrita: frag.negrita,
                    cursiva: frag.cursiva,
                    subrayado: false,
                    tachado: false,
                    vert_align: VertAlign::Ninguno,
                    resaltado: None,
                    tamano: frag.tamano,
                    fuente: frag.fuente.clone(),
                    color: frag.color,
                    enlace: None,
                    enlace_interno: None,
                    nota_pie: Some(id),
                    campo_formulario: None,
                    lang: frag.lang.clone(),
                
                    espaciado_letra_pt: tracking[k],
                });
                continue;
            }
            let hueco = if k == 0 {
                0.0
            } else {
                let prev = &self.fragmentos[k - 1];
                hueco_entre(prev, frag)
            };
            // Un hueco solo es un espacio de palabra si mide como un
            // espacio real: los fragmentos de una misma palabra que el
            // exportador parte en el TJ (p. ej. "or" + "igen" de
            // PowerPoint) quedan con un hueco de décimas de punto por
            // el error de medida del ancho; con el umbral fijo de
            // 0.3 pt ese hueco partía la palabra ("or igen"). El
            // umbral es `Config::espacio_factor` × el tamaño de fuente
            // (medido: con 0.2× se unían espacios reales en títulos
            // grandes, como "SELECCIÓNNATURAL"; con 0.05× se volvían
            // a partir palabras, como "(Evolución Convergente)").
            // (v0.32) Un hueco ancho es un solo espacio: los espacios
            // múltiples heredados de la justificación del PDF
            // ("cambios   producidos", "EVOLUCIÓN  CONVERGENTE") se
            // colapsan a uno. La sangría intencional no pasa por aquí
            // (va como indent del párrafo), así que no se pierde nada.
            // (v0.52, W1) El hueco se mide sin el tracking de la
            // línea: un hueco de tracking no es un espacio de palabra.
            let n_espacios = if hueco > seguimiento + config.espacio_factor * frag.tamano { 1 } else { 0 };
            let espacio = n_espacios >= 1;
            let segmentos = segmentos_url(&frag.texto, frag.enlace.as_deref());
            for (i_seg, (texto_seg, enlace_seg)) in segmentos.iter().enumerate() {
                // Enlace interno (v0.15): si el fragmento es un /GoTo,
                // TODOS sus segmentos llevan el marcador y ninguno lleva
                // URI (el texto del enlace no es una URL).
                let enlace_interno_seg = frag.enlace_interno.clone();
                let enlace_seg_efectivo: Option<String> =
                    if enlace_interno_seg.is_some() {
                        None
                    } else {
                        enlace_seg.clone()
                    };
                let espacio_seg = espacio && i_seg == 0;
                // Alineación vertical del fragmento (v0.11): del
                // desplazamiento de su línea base (Ts o Tm/Td). Umbral
                // 0.75 pt: el desplazamiento real de un superíndice
                // mide 2-5 pt; por debajo es ruido de medida.
                let vert_align = if frag.desplazamiento <= -0.75 {
                    VertAlign::Super
                } else if frag.desplazamiento >= 0.75 {
                    VertAlign::Sub
                } else {
                    VertAlign::Ninguno
                };
                let mismo_formato = corridas.last().map(|c: &Corrida| {
                    c.negrita == frag.negrita
                        && c.cursiva == frag.cursiva
                        && c.subrayado == frag.subrayado
                        && c.tachado == frag.tachado
                        && c.vert_align == vert_align
                        && c.resaltado == frag.resaltado
                        && (c.tamano - frag.tamano).abs() < 0.5
                        && c.fuente == frag.fuente
                        && c.color == frag.color
                        && c.enlace.as_deref() == enlace_seg_efectivo.as_deref()
                        && c.enlace_interno == enlace_interno_seg
                        && c.campo_formulario == frag.campo_formulario
                        && c.lang == frag.lang
                        && (c.espaciado_letra_pt - tracking[k]).abs() < 0.05
                        && c.nota_pie.is_none()
                        // (v0.90, R139) No fusionar a través de un
                        // cambio de dirección: la corrida RTL pura
                        // lleva w:rtl al emitir y mezclada con
                        // latino lo perdería.
                        && !(direccion_fragmento(&c.texto) == DireccionTexto::Ltr
                            && direccion_fragmento(&frag.texto)
                                == DireccionTexto::Rtl)
                        && !(direccion_fragmento(&c.texto) == DireccionTexto::Rtl
                            && direccion_fragmento(&frag.texto)
                                == DireccionTexto::Ltr)
                });
                // No duplica un espacio que ya trae el texto anterior.
                let ya_hay_espacio = corridas
                    .last()
                    .map(|c| c.texto.ends_with(char::is_whitespace))
                    .unwrap_or(false);
                let espacio_seg = espacio_seg && !ya_hay_espacio;
                // (v0.52, W1) Dos espacios seguidos son uno solo: si
                // la corrida ya termina en blanco o el hueco ya
                // aporta el espacio, el segmento de solo blancos no
                // añade nada (sin esto, el doble espacio de un
                // justificado letra a letra salía doble).
                if texto_seg.trim().is_empty() && (ya_hay_espacio || espacio_seg) {
                    continue;
                }
                // (v0.32) Colapsa los espacios múltiples del fragmento
                // y quita su espacio inicial cuando el texto anterior
                // ya termina en espacio o se añade el espacio de unión:
                // si no, "EL " + " PROCESO" salía con dos espacios.
                // La sangría inicial de la línea se conserva (puede
                // ser intencional); el resto se colapsa igual.
                let sangria_original: String =
                    texto_seg.chars().take_while(|c| *c == ' ').collect();
                let mut texto_seg = colapsar_espacios(texto_seg);
                if k == 0 && i_seg == 0 {
                    if sangria_original.len() > 1 {
                        texto_seg = format!(
                            "{}{}",
                            sangria_original,
                            texto_seg.trim_start_matches(' ')
                        );
                    }
                } else if ya_hay_espacio || espacio_seg {
                    texto_seg = texto_seg.trim_start_matches(' ').to_string();
                }
                let texto_seg: &str = &texto_seg;
                match (mismo_formato, espacio_seg) {
                    (Some(true), true) => {
                        if let Some(ult) = corridas.last_mut() {
                            for _ in 0..n_espacios {
                                ult.texto.push(' ');
                            }
                            ult.texto.push_str(texto_seg);
                        }
                    }
                    (Some(true), false) => {
                        if let Some(ult) = corridas.last_mut() {
                            ult.texto.push_str(texto_seg);
                        }
                    }
                    (_, true) => {
                        corridas.push(Corrida {
                            texto: format!("{}{}", " ".repeat(n_espacios), texto_seg),
                            negrita: frag.negrita,
                            cursiva: frag.cursiva,
                            subrayado: frag.subrayado,
                            tachado: frag.tachado,
                            vert_align,
                            resaltado: frag.resaltado.clone(),
                            tamano: frag.tamano,
                            fuente: frag.fuente.clone(),
                            color: frag.color,
                            enlace: enlace_seg_efectivo.clone(),
                            enlace_interno: enlace_interno_seg.clone(),
                            nota_pie: None,
                            campo_formulario: frag.campo_formulario.clone(),
                            lang: frag.lang.clone(),
                        
                            espaciado_letra_pt: tracking[k],
                        });
                    }
                    (_, false) => {
                        corridas.push(Corrida {
                            texto: texto_seg.to_string(),
                            negrita: frag.negrita,
                            cursiva: frag.cursiva,
                            subrayado: frag.subrayado,
                            tachado: frag.tachado,
                            vert_align,
                            resaltado: frag.resaltado.clone(),
                            tamano: frag.tamano,
                            fuente: frag.fuente.clone(),
                            color: frag.color,
                            enlace: enlace_seg_efectivo.clone(),
                            enlace_interno: enlace_interno_seg.clone(),
                            nota_pie: None,
                            campo_formulario: frag.campo_formulario.clone(),
                            lang: frag.lang.clone(),
                        
                            espaciado_letra_pt: tracking[k],
                        });
                    }
                }
            }
        }
        // El espacio al final de la línea no significa nada: se quita.
        if let Some(ult) = corridas.last_mut() {
            let recortado = ult.texto.trim_end().to_string();
            ult.texto = recortado;
        }
        // Un espacio inicial (p. ej. tras quitar un marcador) tampoco.
        if let Some(prim) = corridas.first_mut() {
            if prim.nota_pie.is_none() {
                let recortado = prim.texto.trim_start().to_string();
                prim.texto = recortado;
            }
        }
        // (v0.77, R83) El tracking de la etiqueta también separa
        // su prefijo corto («1 · » antes de «ABRAHÁN»): sin él la
        // palabra con tracking empezaba ~6 pt a la izquierda.
        for k in 1..corridas.len() {
            let t = corridas[k].espaciado_letra_pt;
            if t > 0.0
                && corridas[k - 1].espaciado_letra_pt == 0.0
                && corridas[k - 1].texto.chars().count() <= 5
                && corridas[k - 1].texto.ends_with(' ')
            {
                corridas[k - 1].espaciado_letra_pt = t;
            }
        }
        corridas
    }
}

/// Empareja cada fragmento con las líneas finas dibujadas de su
/// página y marca su subrayado/tachado. Una línea fina es subrayado
/// si pasa 0-3 pt bajo la línea base del fragmento (LibreOffice la
/// dibuja a 1.4 pt; Skia/Chrome a ~1.2 pt; la distancia crece con el
/// tamaño de fuente) y tachado si cruza la mitad del glifo (0.2-0.65
/// × tamaño sobre la base). Además la línea debe solapar más de la
/// mitad del fragmento y no ser mucho más larga que el GRUPO de la
/// línea (fragmentos de la misma base con huecos pequeños: un título
/// se parte en letras sueltas pero su subrayado abarca todo el
/// renglón). Así un borde de tabla —que abarca toda la celda y queda
/// ~4 pt bajo la base— no se confunde con un subrayado.
pub(crate) fn marcar_subrayados(
    fragmentos: &mut [Fragmento],
    lineas_finas: &[crate::pdf_entrada::LineaFina],
) {
    if lineas_finas.is_empty() {
        return;
    }
    // Ancho del grupo de cada fragmento: fragmentos en la misma base
    // (tolerancia 1 pt) con huecos de hasta 20 pt entre ellos.
    let mut orden: Vec<usize> = (0..fragmentos.len()).collect();
    orden.sort_by(|&a, &b| {
        fragmentos[a]
            .y
            .partial_cmp(&fragmentos[b].y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                fragmentos[a]
                    .x
                    .partial_cmp(&fragmentos[b].x)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    let mut ancho_grupo = vec![0.0f32; fragmentos.len()];
    let mut i = 0;
    while i < orden.len() {
        let mut j = i;
        let mut x0 = fragmentos[orden[i]].x;
        let mut x1 = fragmentos[orden[i]].x + fragmentos[orden[i]].ancho;
        let y0 = fragmentos[orden[i]].y;
        while j + 1 < orden.len() {
            let k = orden[j + 1];
            let f = &fragmentos[k];
            if (f.y - y0).abs() > 1.0 || f.x - x1 > 20.0 {
                break;
            }
            x0 = x0.min(f.x);
            x1 = x1.max(f.x + f.ancho);
            j += 1;
        }
        for k in i..=j {
            ancho_grupo[orden[k]] = (x1 - x0).max(1.0);
        }
        i = j + 1;
    }
    for (idx, frag) in fragmentos.iter_mut().enumerate() {
        if frag.angulo.abs() > 1.0 || frag.ancho <= 0.0 {
            continue;
        }
        let x0 = frag.x;
        let x1 = frag.x + frag.ancho;
        // El subrayado cae ~0.1× el tamaño bajo la base; se admite
        // hasta 2.5 pt (o 0.15×tam si la fuente es grande).
        let max_bajo = 2.5f32.max(0.15 * frag.tamano);
        for l in lineas_finas {
            if l.grosor > 2.5 {
                continue;
            }
            let solape = l.x1.min(x1) - l.x0.max(x0);
            if solape <= 0.5 * frag.ancho {
                continue;
            }
            let largo_linea = l.x1 - l.x0;
            if largo_linea > 1.4 * ancho_grupo[idx] + 4.0 {
                continue;
            }
            let bajo_base = l.y - frag.y;
            if (-0.5..=max_bajo).contains(&bajo_base) {
                frag.subrayado = true;
            }
            let sobre_base = frag.y - l.y;
            let min_t = 0.2 * frag.tamano;
            let max_t = 0.65 * frag.tamano;
            if sobre_base >= min_t && sobre_base <= max_t {
                frag.tachado = true;
            }
        }
    }
}

/// Color de resaltado de Word (w:highlight) más cercano a un RGB
/// (v0.11): la anotación /Highlight trae su color en /C y Word solo
/// admite estos 15 valores.
pub(crate) fn color_resaltado(rgb: (u8, u8, u8)) -> &'static str {
    const PALETA: [((u8, u8, u8), &str); 15] = [
        ((255, 255, 0), "yellow"),
        ((0, 255, 0), "green"),
        ((0, 255, 255), "cyan"),
        ((255, 0, 255), "magenta"),
        ((0, 0, 255), "blue"),
        ((255, 0, 0), "red"),
        ((0, 0, 139), "darkBlue"),
        ((0, 139, 139), "darkCyan"),
        ((0, 128, 0), "darkGreen"),
        ((139, 0, 139), "darkMagenta"),
        ((139, 0, 0), "darkRed"),
        ((128, 128, 0), "darkYellow"),
        ((128, 128, 128), "darkGray"),
        ((211, 211, 211), "lightGray"),
        ((0, 0, 0), "black"),
    ];
    let dist = |c: (u8, u8, u8)| {
        let (dr, dg, db) = (
            c.0 as i32 - rgb.0 as i32,
            c.1 as i32 - rgb.1 as i32,
            c.2 as i32 - rgb.2 as i32,
        );
        dr * dr + dg * dg + db * db
    };
    PALETA
        .iter()
        .min_by_key(|(c, _)| dist(*c))
        .map(|(_, n)| *n)
        .unwrap_or("yellow")
}

/// Marca los fragmentos cubiertos por resaltados (v0.11): `quads` son
/// (x0, y0, x1, y1, color) en coordenadas desde arriba. Devuelve el
/// nº de fragmentos marcados. Un fragmento queda marcado si el quad
/// cubre más de la mitad de su ancho y su altura toca la del glifo.
pub(crate) fn marcar_resaltados(
    fragmentos: &mut [Fragmento],
    quads: &[(f32, f32, f32, f32, String)],
) -> usize {
    if quads.is_empty() {
        return 0;
    }
    let mut marcados = 0usize;
    for frag in fragmentos.iter_mut() {
        if frag.angulo.abs() > 1.0 || frag.ancho <= 0.0 {
            continue;
        }
        let fx0 = frag.x;
        let fx1 = frag.x + frag.ancho;
        let fy0 = frag.y - frag.tamano * 0.8;
        let fy1 = frag.y + 2.0;
        for (qx0, qy0, qx1, qy1, color) in quads {
            let solape_x = fx1.min(*qx1) - fx0.max(*qx0);
            if solape_x <= 0.5 * frag.ancho {
                continue;
            }
            if fy1 < *qy0 || fy0 > *qy1 {
                continue;
            }
            frag.resaltado = Some(color.clone());
            marcados += 1;
            break;
        }
    }
    marcados
}

/// Agrupa fragmentos en líneas por línea base.
/// ¿Carácter fuerte de derecha a izquierda (árabe, hebreo y sus
/// formas de presentación)? Los diacríticos y los dígitos son neutros.
pub(crate) fn es_rtl_fuerte(c: char) -> bool {
    let n = c as u32;
    (0x0590..=0x05FF).contains(&n)
        || (0x0600..=0x06FF).contains(&n)
        || (0x0750..=0x077F).contains(&n)
        || (0x08A0..=0x08FF).contains(&n)
        || (0xFB50..=0xFDFF).contains(&n)
        || (0xFE70..=0xFEFF).contains(&n)
}

/// ¿Carácter fuerte de izquierda a derecha (cualquier letra que no sea
/// RTL)? Los dígitos y la puntuación son neutros.
pub(crate) fn es_ltr_fuerte(c: char) -> bool {
    c.is_alphabetic() && !es_rtl_fuerte(c)
}

/// Dirección de un fragmento por sus letras: Rtl si trae letras RTL y
/// ninguna latina; Ltr si trae latinas y ninguna RTL; Neutro si es
/// mixto (p. ej. "حَبيبي habibi") o no trae letras.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DireccionTexto {
    Rtl,
    Ltr,
    Neutro,
}

pub(crate) fn direccion_fragmento(texto: &str) -> DireccionTexto {
    let mut rtl = 0usize;
    let mut ltr = 0usize;
    for c in texto.chars() {
        if es_rtl_fuerte(c) {
            rtl += 1;
        } else if es_ltr_fuerte(c) {
            ltr += 1;
        }
    }
    match (rtl, ltr) {
        (0, 0) => DireccionTexto::Neutro,
        (_, 0) => DireccionTexto::Rtl,
        (0, _) => DireccionTexto::Ltr,
        _ => DireccionTexto::Neutro,
    }
}

/// Invierte cada racha máxima de fragmentos puramente RTL dentro de
/// una línea (que ya viene ordenada por x creciente, es decir, en
/// orden visual). Una línea árabe de dos palabras ["عليكم" (x=100),
/// "السلام" (x=50)] queda ["السلام", "عليكم"], su orden de lectura.
/// Una racha de un solo fragmento no se toca.
pub(crate) fn reordenar_rtl_fragmentos(fragmentos: &mut [Fragmento]) {
    let n = fragmentos.len();
    let mut i = 0usize;
    while i < n {
        if direccion_fragmento(&fragmentos[i].texto) != DireccionTexto::Rtl {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < n && direccion_fragmento(&fragmentos[j].texto) == DireccionTexto::Rtl {
            j += 1;
        }
        if j - i >= 2 {
            fragmentos[i..j].reverse();
        }
        i = j;
    }
}

/// Límites x de cada carácter de un fragmento (n+1 valores: el
/// arranque de cada carácter y el fin del último). Con glifos_x del
/// intérprete son las posiciones reales dibujadas; sin ellas se
/// estiman por anchos típicos (AFM de Helvetica para el latino)
/// escalados al ancho medido del fragmento.
fn limites_glifo(frag: &Fragmento) -> Vec<f32> {
    let chars: Vec<char> = frag.texto.chars().collect();
    if frag.glifos_x.len() == chars.len() && !chars.is_empty() {
        let mut limites = frag.glifos_x.clone();
        limites.push(frag.x + frag.ancho);
        return limites;
    }
    let tabla = crate::anchos_base::anchos_base14("Helvetica");
    let ancho_char = |c: char| -> f32 {
        if (c as u32) < 256 {
            if let Some(t) = tabla {
                let w = t[c as usize];
                if w > 0 {
                    return w as f32;
                }
            }
        }
        match c {
            ' ' => 278.0,
            c if c.is_alphanumeric() => 556.0,
            _ => 278.0,
        }
    };
    let total: f32 = chars.iter().map(|c| ancho_char(*c)).sum();
    let mut limites = Vec::with_capacity(chars.len() + 1);
    let mut acum = 0.0f32;
    for c in &chars {
        limites.push(if total > 0.0 {
            frag.x + frag.ancho * acum / total
        } else {
            frag.x
        });
        acum += ancho_char(*c);
    }
    limites.push(frag.x + frag.ancho);
    limites
}

/// (v0.90, R138) Entrelaza por posición de glifo: qué pasa — un
/// glifo de fuente de respaldo (el saltillo ʼ del didxazá, un «:»)
/// va en su propio Tj en su x correcta, dentro del span de la
/// línea principal que abarca todo el renglón; al ordenar los
/// fragmentos por su x de arranque, el glifo caía al final de la
/// línea («…na aʼ : ʼ»). Por qué: se ordenaba por arranque de
/// fragmento, no por posición de glifo. Regla general: un
/// fragmento corto contenido en el span de otro largo de la misma
/// línea y base parte al largo por el límite de glifo más cercano
/// a su x y queda entre las dos mitades, en su sitio. El hueco que
/// el productor dejó para el glifo llega como espacio marcador en
/// el texto principal (ajuste TJ): si tras el glifo queda hueco de
/// palabra, el espacio se conserva detrás de él; si el glifo llena
/// el hueco (dentro de palabra), el marcador se quita. Guardas: misma
/// base y tamaño parecido, horizontal, sin nota al pie ni campo de
/// formulario, contenedor no RTL (su orden lo manda el bidi) y
/// contenido de como mucho 12 caracteres y la mitad de ancho.
pub(crate) fn entrelazar_contenidos(fragmentos: &mut Vec<Fragmento>) {
    let candidato = |f: &Fragmento| {
        !f.texto.trim().is_empty()
            && f.texto.chars().count() <= 12
            && f.nota_pie.is_none()
            && f.campo_formulario.is_none()
            && !f.vertical
            && f.angulo.abs() <= 1.0
            && f.ancho > 0.0
    };
    let contenedor = |l: &Fragmento, c: &Fragmento| {
        l.texto.chars().count() >= 6
            && l.ancho > 2.0 * c.ancho
            && l.nota_pie.is_none()
            && l.campo_formulario.is_none()
            && !l.vertical
            && l.angulo.abs() <= 1.0
            && (l.y - c.y).abs() <= 1.5
            && (l.desplazamiento - c.desplazamiento).abs() <= 0.75
            && (l.tamano - c.tamano).abs() <= (0.35 * l.tamano).max(2.0)
            && direccion_fragmento(&l.texto) != DireccionTexto::Rtl
            && c.x >= l.x - 0.5
            && c.x + c.ancho <= l.x + l.ancho + 0.5
            // El glifo de respaldo va en el hueco que el productor
            // dejó para él, y ese hueco llega como espacio marcador
            // en el texto principal (ajuste TJ o espacio en el Tj).
            // Sin marcador, el fragmento corto se solapa con letras
            // de la principal: es otra capa de texto (la captura de
            // una figura, una celda vecina), no un glifo de la
            // línea, y partirla regresaba el pesado (tablas 46->47).
            && {
                let limites = limites_glifo(l);
                l.texto.chars().enumerate().any(|(p, ch)| {
                    ch == ' '
                        && c.x >= limites[p] - 0.5
                        && c.x < limites[p + 1] - 0.25
                        && c.x + c.ancho <= limites[p + 1] + 0.5 * l.tamano
                        // Y el glifo cabe en el hueco: uno más ancho
                        // que el marcador es otra capa sobre un
                        // espacio de palabra real (el «-» de una
                        // captura sobre «Model Result», pesado).
                        && c.ancho <= limites[p + 1] - limites[p] + 1.0
                })
            }
    };
    // Cada glifo contenido se entrelaza una sola vez: tras partir,
    // sigue dentro del span de la mitad derecha y no debe reabrirla.
    let mut hechos: Vec<(u32, i64, String)> = Vec::new();
    for _ in 0..fragmentos.len() * 4 + 16 {
        let mut hallado: Option<(usize, usize)> = None;
        for ci in 0..fragmentos.len() {
            let c = &fragmentos[ci];
            if !candidato(c)
                || hechos.contains(&(c.orden, (c.x * 100.0) as i64, c.texto.clone()))
            {
                continue;
            }
            for li in 0..fragmentos.len() {
                if li != ci && contenedor(&fragmentos[li], c) {
                    hallado = Some((ci, li));
                    break;
                }
            }
            if hallado.is_some() {
                break;
            }
        }
        let Some((ci, li)) = hallado else { break };
        let c = fragmentos[ci].clone();
        hechos.push((c.orden, (c.x * 100.0) as i64, c.texto.clone()));
        let l = fragmentos[li].clone();
        if std::env::var_os("NWISH_DEBUG_ENTRELAZAR").is_some() {
            eprintln!(
                "[entrelazar] glifo {:?} x={:.1} ancho={:.1} tam={:.1} fuente={:?} en {:?} x={:.1} ancho={:.1} tam={:.1} fuente={:?}",
                c.texto, c.x, c.ancho, c.tamano, c.fuente,
                l.texto, l.x, l.ancho, l.tamano, l.fuente
            );
        }
        let (izq, der) = partir_en_glifo(&l, &c);
        let mut nuevos: Vec<Fragmento> = Vec::with_capacity(fragmentos.len() + 1);
        for (k, f) in fragmentos.drain(..).enumerate() {
            if k == ci {
                continue;
            } else if k == li {
                if let Some(f) = izq.clone() {
                    nuevos.push(f);
                }
                nuevos.push(c.clone());
                if let Some(f) = der.clone() {
                    nuevos.push(f);
                }
            } else {
                nuevos.push(f);
            }
        }
        *fragmentos = nuevos;
    }
}

/// Parte el fragmento largo `l` por el sitio del glifo contenido
/// `c`: devuelve (mitad izquierda, mitad derecha), cualquiera de
/// las dos puede faltar si el glifo va al principio o al final.
fn partir_en_glifo(l: &Fragmento, c: &Fragmento) -> (Option<Fragmento>, Option<Fragmento>) {
    let chars: Vec<char> = l.texto.chars().collect();
    let limites = limites_glifo(l);
    let n = chars.len();
    // Espacio marcador: el glifo arranca dentro del span de un
    // espacio del texto principal (el hueco que dejó el productor).
    let marcador = (0..n).find(|&p| {
        chars[p] == ' ' && c.x >= limites[p] - 0.5 && c.x < limites[p + 1] - 0.25
    });
    let (i, j) = match marcador {
        Some(p) => {
            // Si tras el glifo queda hueco de palabra, el espacio
            // marcador se conserva detrás; si lo llena, se quita.
            let resto = limites[p + 1] - (c.x + c.ancho);
            if resto >= 0.09 * l.tamano {
                (p, p)
            } else {
                (p, p + 1)
            }
        }
        None => {
            let i = (0..=n)
                .min_by(|&a, &b| {
                    (limites[a] - c.x)
                        .abs()
                        .partial_cmp(&(limites[b] - c.x).abs())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .unwrap_or(n);
            (i, i)
        }
    };
    let glifos = |desde: usize, hasta: usize| -> Vec<f32> {
        if l.glifos_x.len() == n {
            limites[desde..hasta].to_vec()
        } else {
            Vec::new()
        }
    };
    let izq = if i == 0 || chars[..i].iter().all(|c| c.is_whitespace()) {
        None
    } else {
        let mut f = l.clone();
        f.texto = chars[..i].iter().collect();
        f.ancho = (c.x - l.x).max(0.0);
        f.glifos_x = glifos(0, i);
        Some(f)
    };
    let der = if j >= n || chars[j..].iter().all(|c| c.is_whitespace()) {
        None
    } else {
        let mut f = l.clone();
        f.texto = chars[j..].iter().collect();
        f.x = limites[j];
        f.ancho = (l.x + l.ancho - limites[j]).max(0.0);
        f.glifos_x = glifos(j, n);
        Some(f)
    };
    (izq, der)
}

/// ¿Forma de presentación árabe (glifo ya moldeado por el
/// productor, en orden visual)? Bloques FB50–FDFF y FE70–FEFF.
fn es_presentacion(c: char) -> bool {
    matches!(c as u32, 0xFB50..=0xFDFF | 0xFE70..=0xFEFF)
}

/// Letra base de una forma de presentación del bloque FE70–FEFF
/// (la que usan los productores en orden visual): la forma
/// aislada/final/inicial/medial vuelve a su letra, y la ligadura
/// lam-alef a sus dos letras. Tabla por rangos de la
/// descomposición Unicode del bloque; las marcas sueltas
/// (FE70–FE7F) quedan como su marca combinante.
fn base_presentacion(c: char) -> Option<&'static str> {
    const TABLA: &[(u32, u32, &str)] = &[
        (0xFE70, 0xFE71, "\u{064b}"),
        (0xFE72, 0xFE72, "\u{064c}"),
        (0xFE74, 0xFE74, "\u{064d}"),
        (0xFE76, 0xFE77, "\u{064e}"),
        (0xFE78, 0xFE79, "\u{064f}"),
        (0xFE7A, 0xFE7B, "\u{0650}"),
        (0xFE7C, 0xFE7D, "\u{0651}"),
        (0xFE7E, 0xFE7F, "\u{0652}"),
        (0xFE80, 0xFE80, "\u{0621}"),
        (0xFE81, 0xFE82, "\u{0622}"),
        (0xFE83, 0xFE84, "\u{0623}"),
        (0xFE85, 0xFE86, "\u{0624}"),
        (0xFE87, 0xFE88, "\u{0625}"),
        (0xFE89, 0xFE8C, "\u{0626}"),
        (0xFE8D, 0xFE8E, "\u{0627}"),
        (0xFE8F, 0xFE92, "\u{0628}"),
        (0xFE93, 0xFE94, "\u{0629}"),
        (0xFE95, 0xFE98, "\u{062a}"),
        (0xFE99, 0xFE9C, "\u{062b}"),
        (0xFE9D, 0xFEA0, "\u{062c}"),
        (0xFEA1, 0xFEA4, "\u{062d}"),
        (0xFEA5, 0xFEA8, "\u{062e}"),
        (0xFEA9, 0xFEAA, "\u{062f}"),
        (0xFEAB, 0xFEAC, "\u{0630}"),
        (0xFEAD, 0xFEAE, "\u{0631}"),
        (0xFEAF, 0xFEB0, "\u{0632}"),
        (0xFEB1, 0xFEB4, "\u{0633}"),
        (0xFEB5, 0xFEB8, "\u{0634}"),
        (0xFEB9, 0xFEBC, "\u{0635}"),
        (0xFEBD, 0xFEC0, "\u{0636}"),
        (0xFEC1, 0xFEC4, "\u{0637}"),
        (0xFEC5, 0xFEC8, "\u{0638}"),
        (0xFEC9, 0xFECC, "\u{0639}"),
        (0xFECD, 0xFED0, "\u{063a}"),
        (0xFED1, 0xFED4, "\u{0641}"),
        (0xFED5, 0xFED8, "\u{0642}"),
        (0xFED9, 0xFEDC, "\u{0643}"),
        (0xFEDD, 0xFEE0, "\u{0644}"),
        (0xFEE1, 0xFEE4, "\u{0645}"),
        (0xFEE5, 0xFEE8, "\u{0646}"),
        (0xFEE9, 0xFEEC, "\u{0647}"),
        (0xFEED, 0xFEEE, "\u{0648}"),
        (0xFEEF, 0xFEF0, "\u{0649}"),
        (0xFEF1, 0xFEF4, "\u{064a}"),
        (0xFEF5, 0xFEF6, "\u{0644}\u{0622}"),
        (0xFEF7, 0xFEF8, "\u{0644}\u{0623}"),
        (0xFEF9, 0xFEFA, "\u{0644}\u{0625}"),
        (0xFEFB, 0xFEFC, "\u{0644}\u{0627}"),
    ];
    let n = c as u32;
    TABLA
        .iter()
        .find(|(a, b, _)| n >= *a && n <= *b)
        .map(|(_, _, base)| *base)
}

fn es_digito_bidi(c: char) -> bool {
    c.is_ascii_digit() || matches!(c as u32, 0x0660..=0x0669 | 0x06F0..=0x06F9)
}

fn es_marca_combinante(c: char) -> bool {
    matches!(c as u32, 0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2
        | 0x05C4..=0x05C7 | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC
        | 0x06DF..=0x06E4 | 0x06E7..=0x06E8 | 0x06EA..=0x06ED)
}

/// Pasa un tramo en orden visual a orden lógico (v0.90, R139): se
/// invierte la secuencia, pero los números y las palabras latinas
/// conservan su orden interno (en visual ya van de izquierda a
/// derecha: «لاير 123 رعسلا» es «السعر 123 ريال», no 321), las
/// marcas combinantes quedan con su letra y las formas de
/// presentación vuelven a su letra base.
fn invertir_visual(texto: &str) -> String {
    let mut fichas: Vec<String> = Vec::new();
    let mut chars = texto.chars().peekable();
    while let Some(c) = chars.next() {
        if es_marca_combinante(c) {
            match fichas.last_mut() {
                Some(ult) => ult.push(c),
                None => fichas.push(c.to_string()),
            }
        } else if es_digito_bidi(c) || es_ltr_fuerte(c) {
            // Racha LTR (número o palabra latina): orden interno intacto.
            let mut ficha = c.to_string();
            while let Some(&s) = chars.peek() {
                if es_digito_bidi(s) || es_ltr_fuerte(s) {
                    ficha.push(s);
                    chars.next();
                } else {
                    break;
                }
            }
            fichas.push(ficha);
        } else if let Some(base) = base_presentacion(c) {
            fichas.push(base.to_string());
        } else {
            fichas.push(c.to_string());
        }
    }
    fichas.reverse();
    fichas.concat()
}

/// (v0.90, R139) Bidi intra-fragmento: qué pasa — el árabe de un
/// solo Tj en orden visual salía al revés; el reordenamiento de
/// v0.17 solo invertía rachas de fragmentos y una racha de uno no
/// se tocaba, y no se emitía w:rtl. Por qué: el PDF dibuja en
/// orden visual y Word espera orden lógico. Regla general: un
/// fragmento RTL con frase (espacio entre palabras) o con formas
/// de presentación viene en orden visual y pasa a lógico con
/// `invertir_visual`; en un fragmento mixto se invierte solo el
/// tramo RTL con frase o presentación, sin tocar el latino. Una
/// palabra RTL suelta sin presentación no se toca: es
/// indistinguible de la palabra lógica que el productor posiciona
/// en RTL (el caso de dos fragmentos que ya salía bien desde
/// v0.17), y tocarla lo rompería.
pub(crate) fn bidi_intra_fragmento(texto: &str) -> String {
    if !texto.chars().any(es_rtl_fuerte) {
        return texto.to_string();
    }
    // Formas de presentación: al menos 3 glifos. Dos sueltos en
    // una captura (el «ﺗﺤ» del pesado) son ruido de la capa de
    // texto de una figura; invertirlos rompía la identidad con
    // su párrafo y salía una tabla de más (46->47).
    let con_presentacion =
        texto.chars().filter(|c| es_presentacion(*c)).count() >= 3;
    if direccion_fragmento(texto) == DireccionTexto::Rtl {
        if con_presentacion || texto.trim().contains(char::is_whitespace) {
            return invertir_visual(texto);
        }
        return texto.to_string();
    }
    // Mixto: tramos máximos de RTL/neutros/dígitos entre latinos;
    // se invierte el tramo que trae frase o presentación.
    #[derive(PartialEq, Clone, Copy)]
    enum Clase {
        Rtl,
        Ltr,
        Otro,
    }
    let clase = |c: char| {
        if es_rtl_fuerte(c) {
            Clase::Rtl
        } else if es_ltr_fuerte(c) {
            Clase::Ltr
        } else {
            Clase::Otro
        }
    };
    let chars: Vec<char> = texto.chars().collect();
    let mut salida = String::with_capacity(texto.len());
    let mut i = 0usize;
    while i < chars.len() {
        if clase(chars[i]) == Clase::Ltr {
            salida.push(chars[i]);
            i += 1;
            continue;
        }
        // Tramo sin latino: del primer RTL al último RTL inclusive.
        let mut j = i;
        while j < chars.len() && clase(chars[j]) != Clase::Ltr {
            j += 1;
        }
        let tramo = &chars[i..j];
        let ini = tramo.iter().position(|c| clase(*c) == Clase::Rtl);
        let fin = tramo.iter().rposition(|c| clase(*c) == Clase::Rtl);
        match (ini, fin) {
            (Some(a), Some(b)) => {
                let nucleo: String = tramo[a..=b].iter().collect();
                salida.extend(&tramo[..a]);
                if nucleo.chars().filter(|c| es_presentacion(*c)).count() >= 3
                    || nucleo.contains(char::is_whitespace)
                {
                    salida.push_str(&invertir_visual(&nucleo));
                } else {
                    salida.push_str(&nucleo);
                }
                salida.extend(&tramo[b + 1..]);
            }
            _ => salida.extend(tramo),
        }
        i = j;
    }
    salida
}

/// Orden de lectura de los fragmentos de una línea (v0.90): por x,
/// entrelazado por posición de glifo (R138), bidi intra-fragmento
/// (R139) y rachas RTL entre fragmentos (v0.17). Lo comparten la
/// reconstrucción, el verificador y VERA: los tres leen la línea
/// igual o el verificador cuenta palabras que el Word ya unió.
pub(crate) fn ordenar_fragmentos_linea(fragmentos: &mut Vec<Fragmento>) {
    fragmentos.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
    entrelazar_contenidos(fragmentos);
    for f in fragmentos.iter_mut() {
        let nuevo = bidi_intra_fragmento(&f.texto);
        if nuevo != f.texto {
            f.texto = nuevo;
            f.glifos_x.clear();
        }
    }
    reordenar_rtl_fragmentos(fragmentos);
}

/// Hueco (espacio vacío) entre dos fragmentos consecutivos de una
/// línea, en su orden de lectura: da igual que la línea se lea de
/// izquierda a derecha o al revés (una línea RTL reordenada tiene el
/// fragmento siguiente a la IZQUIERDA del anterior). Si se solapan,
/// el hueco es negativo, como antes.
/// Hueco entre dos fragmentos consecutivos de una línea, en puntos.
/// En horizontal se mide en x; en vertical (texto girado, v0.18) se
/// mide en y: el hueco tras el tramo anterior (su ancho es su largo
/// en la dirección del texto). Si es <= 0.1× el tamaño, no hay espacio.
pub(crate) fn hueco_entre(prev: &Fragmento, frag: &Fragmento) -> f32 {
    // Vertical = ángulo cerca de ±90° (el texto corre en y). Un
    // ángulo de 180° (boca abajo) corre en horizontal, como 0°.
    // El hueco en y solo vale dentro de la misma columna (misma x,
    // tolerancia 4 pt como en reconstruir_rotados): dos fragmentos
    // verticales de columnas distintas que comparten y no son
    // consecutivos en el texto, y su hueco se mide en x (si no, el
    // hueco en y sale negativo y dos palabras se pegan, "leftx").
    let vertical = |a: f32| (a.abs() - 90.0).abs() <= 45.0;
    if vertical(prev.angulo)
        && vertical(frag.angulo)
        && (frag.x - prev.x).abs() <= 4.0
    {
        if frag.y >= prev.y {
            frag.y - (prev.y + prev.ancho)
        } else {
            prev.y - (frag.y + frag.ancho)
        }
    } else if frag.x < prev.x {
        prev.x - (frag.x + frag.ancho)
    } else {
        frag.x - (prev.x + prev.ancho)
    }
}

/// Seguimiento (tracking) de una línea (v0.52, W1): el menor hueco
/// entre fragmentos consecutivos, cuando la línea trae glifos de
/// espacio. Algunos productores (Skia/Chromium) dibujan el texto
/// letra a letra con un tracking constante sumado a cada avance (en
/// este PDF, +3,0 unidades en la cabecera) y ponen los espacios como
/// glifos: sin corregir, el hueco de tracking (2,25 pt a 8,25 pt)
/// supera el umbral de palabra (0,1×) y cada letra salía separada
/// ("A M A R A N T O"). El tracking es el menor hueco de la línea
/// (los huecos entre letras son tracking puro; los de palabra llevan
/// además el glifo de espacio). Solo se aplica si la línea trae un
/// glifo de espacio: sin él, los huecos SON los espacios de palabra
/// (regla v0.32) y el mínimo sería un espacio real. Se devuelve
/// recortado a ≥ 0 (un hueco negativo es solape, no tracking).
pub(crate) fn seguimiento_linea(fragmentos: &[Fragmento]) -> f32 {
    let refs: Vec<&Fragmento> = fragmentos.iter().collect();
    seguimiento_linea_refs(&refs)
}

/// Igual que `seguimiento_linea`, para quien ya tiene los fragmentos
/// por referencia (v0.67, R47: el verificador y `vera::lineas_pdf`
/// agrupan referencias y no deben clonar la línea para medirla).
pub(crate) fn seguimiento_linea_refs(fragmentos: &[&Fragmento]) -> f32 {
    let trae_espacio_glifo = fragmentos
        .iter()
        .any(|f| !f.texto.is_empty() && f.texto.trim().is_empty());
    if !trae_espacio_glifo {
        return 0.0;
    }
    // (v0.79, R102) El tracking es de texto letra a letra; si los
    // fragmentos son palabras, el hueco mínimo es el espacio de
    // palabra justificado, no tracking, y restarlo pega palabras.
    let con_texto: Vec<&&Fragmento> = fragmentos
        .iter()
        .filter(|f| !f.texto.trim().is_empty())
        .collect();
    let sueltas = con_texto
        .iter()
        .filter(|f| f.texto.trim().chars().count() <= 1)
        .count();
    if con_texto.is_empty() || sueltas * 2 < con_texto.len() {
        return 0.0;
    }
    let mut min = f32::INFINITY;
    for par in fragmentos.windows(2) {
        let h = hueco_entre(par[0], par[1]);
        if h < min {
            min = h;
        }
    }
    if min.is_finite() {
        min.max(0.0)
    } else {
        0.0
    }
}

pub(crate) fn agrupar_lineas(fragmentos: &[Fragmento], alto_pagina: f32) -> Vec<Linea> {
    let mut frags: Vec<Fragmento> = fragmentos.to_vec();
    // Quita fragmentos vacíos y líneas de pie (número de página, por si acaso).
    // (v0.52, W1) El fragmento de solo espacios es un espacio de
    // palabra (viene del intérprete): se conserva; solo se quitan
    // los fragmentos sin texto.
    frags.retain(|f| !f.texto.is_empty() || f.nota_pie.is_some());
    // Orden de lectura por estructura (v0.14): si al menos la mitad de
    // los fragmentos trae orden de estructura, se ordenan por él (el
    // orden lógico del documento, no el orden en que el PDF dibujó el
    // texto). Los fragmentos sin orden se interpolan al orden del
    // fragmento marcado más cercano en y; si no hay ninguno marcado,
    // van al final. Si no hay estructura, se ordena por coordenadas
    // como siempre.
    let con_orden = frags
        .iter()
        .filter(|f| f.orden_estructura.is_some())
        .count();
    // (v0.33) ¿Se ordenó por estructura? El pase de promoción de
    // títulos del final solo actúa en ese caso.
    let uso_estructura = con_orden > 0 && con_orden * 2 >= frags.len();
    if uso_estructura {
        let claves: Vec<usize> = frags
            .iter()
            .map(|f| {
                if let Some(o) = f.orden_estructura {
                    return o;
                }
                let mut mejor: Option<(f32, usize)> = None;
                for g in &frags {
                    if let Some(o) = g.orden_estructura {
                        let d = (g.y - f.y).abs();
                        if mejor.map_or(true, |(dm, _)| d < dm) {
                            mejor = Some((d, o));
                        }
                    }
                }
                mejor.map(|(_, o)| o).unwrap_or(usize::MAX)
            })
            .collect();
        let mut indices: Vec<usize> = (0..frags.len()).collect();
        indices.sort_by(|&a, &b| {
            claves[a]
                .cmp(&claves[b])
                .then(
                    frags[a]
                        .y
                        .partial_cmp(&frags[b].y)
                        .unwrap_or(std::cmp::Ordering::Equal),
                )
                .then(
                    frags[a]
                        .x
                        .partial_cmp(&frags[b].x)
                        .unwrap_or(std::cmp::Ordering::Equal),
                )
        });
        frags = indices.into_iter().map(|i| frags[i].clone()).collect();
    } else {
        frags.sort_by(|a, b| {
            a.y.partial_cmp(&b.y)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
        });
    }
    let mut lineas: Vec<Linea> = Vec::new();
    for frag in frags {
        // (v0.87, R135) El pie declarado por el productor no se
        // salta por zona: si no se levantó a la parte footer, se
        // conserva como línea en su posición.
        if frag.y > alto_pagina - 55.0
            && frag.artefacto != Some(crate::pdf_entrada::ClaseArtefacto::Pie)
        {
            continue; // pie de página
        }
        // La línea es la de la misma base (tolerancia 2.5 pt). Con
        // orden de estructura los fragmentos de una misma línea pueden
        // no ser consecutivos en la lista, así que se busca en todas
        // las líneas, no solo en la última: con orden por coordenadas
        // la y es monótona y el resultado es el mismo que antes.
        let mut idx: Option<usize> = None;
        for (k, l) in lineas.iter().enumerate() {
            if (frag.y - l.y).abs() <= 2.5 {
                idx = Some(k);
                break;
            }
        }
        if let Some(k) = idx {
            lineas[k].fragmentos.push(frag);
            let t = lineas[k].fragmentos.last().unwrap().tamano;
            lineas[k].tamano = lineas[k].tamano.max(t);
        } else {
            lineas.push(Linea {
                x: frag.x,
                y: frag.y,
                tamano: frag.tamano,
                fragmentos: vec![frag],
                capitular: None,
            });
        }
    }
    for linea in &mut lineas {
        // Orden de lectura (v0.17 + v0.90 R138/R139): por x,
        // entrelazado por posición de glifo, bidi intra-fragmento
        // y rachas RTL entre fragmentos. El PDF dibuja en orden
        // visual, no lógico; ver ordenar_fragmentos_linea.
        ordenar_fragmentos_linea(&mut linea.fragmentos);
        linea.x = linea
            .fragmentos
            .iter()
            .map(|f| f.x)
            .fold(f32::INFINITY, f32::min);
        if linea.x == f32::INFINITY {
            linea.x = 0.0;
        }
    }
    // Fusiona líneas de fragmentos desplazados (v0.11): un superíndice
    // o subíndice escrito con Tm/Td (sin Ts) queda como su propia línea
    // porque su base difiere 2-5 pt de la del renglón. Si una línea es
    // "pequeña" (poco texto, fuente menor) y su base está a menos de
    // 0.45× el tamaño del renglón vecino, sin solapar en x con él, es un
    // fragmento desplazado de ese renglón, no un renglón propio: se
    // funde en él marcando el desplazamiento. Los de Ts ya vienen en su
    // línea (su y es la base lógica) y no pasan por aquí.
    let mut i = 0usize;
    while i + 1 < lineas.len() {
        let (a, b) = (&lineas[i], &lineas[i + 1]);
        let ancho = |l: &Linea| l.fragmentos.iter().map(|f| f.ancho).sum::<f32>();
        let (ancho_a, ancho_b) = (ancho(a), ancho(b));
        // La línea pequeña es la desplazada; la ancha, la base.
        let (idx_peq, idx_base) = if ancho_a <= 0.6 * ancho_b {
            (i, i + 1)
        } else if ancho_b <= 0.6 * ancho_a {
            (i + 1, i)
        } else {
            i += 1;
            continue;
        };
        let (peq, base) = (&lineas[idx_peq], &lineas[idx_base]);
        let tam_base = base.tamano.max(6.0);
        let despl = peq.y - base.y;
        let tam_peq = peq.tamano;
        let mas_pequeno = tam_peq <= 0.85 * tam_base
            || peq.fragmentos.iter().any(|f| f.desplazamiento != 0.0);
        // (v0.47, WB-2) Un fragmento desplazado (super/subíndice)
        // es CORTO: un exponente, un sufijo ordinal o un marcador de
        // nota tienen 4 caracteres como mucho (mismo umbral que
        // `marcar_desplazados_en_linea`). Una línea más larga es un
        // renglón propio aunque su base difiera unos puntos: sin
        // esto, un renglón de texto corrido con interlineado
        // apretado (la tabla estelar del Cosmos: «Menos de 3.500
        // grados» a 6 pt de su vecino, fuente de 5,5 pt) se
        // fusionaba como superíndice y en Word salía solapado sobre
        // su propio renglón. Se respeta el desplazamiento ya marcado
        // por el productor (Ts): ese sí es un desplazado real. El
        // conteo equivale a `texto.trim().chars().count()` sobre el
        // texto junto, pero corta en 5 sin juntar la cadena: basta
        // saber si pasa de 4, y no se paga una cadena por cada par
        // de líneas.
        let mut n_chars_peq = 0usize;
        let mut visto_no_blanco = false;
        let mut cola_blanca = 0usize;
        'conteo: for f in peq.fragmentos.iter() {
            for c in f.texto.chars() {
                if c.is_whitespace() {
                    if visto_no_blanco {
                        cola_blanca += 1;
                    }
                } else {
                    visto_no_blanco = true;
                    n_chars_peq += cola_blanca + 1;
                    cola_blanca = 0;
                    if n_chars_peq > 4 {
                        break 'conteo;
                    }
                }
            }
        }
        let x0_peq = peq.fragmentos.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
        let x1_peq = peq
            .fragmentos
            .iter()
            .map(|f| f.x + f.ancho)
            .fold(0.0f32, f32::max);
        let x0_base = base.fragmentos.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
        let x1_base = base
            .fragmentos
            .iter()
            .map(|f| f.x + f.ancho)
            .fold(0.0f32, f32::max);
        // (v0.35) El desplazado debe estar junto al renglón base, no
        // en otra columna: un superíndice/subíndice real va pegado a
        // su texto (al final del renglón o dentro de él), mientras
        // que una línea de otra columna a la misma altura no se solapa
        // en x pero queda a decenas de puntos (la leyenda de la
        // Figura 1.1, a 36 pt del cuerpo, se fusionaba como subíndice
        // y sus renglones salían desplazados y solapados en Word). El
        // hueco máximo es 12 pt: un desplazado sigue a su palabra
        // casi pegado; el canal entre columnas mide 18 pt o más.
        let hueco_horizontal = if x1_peq <= x0_base + 1.0 {
            x0_base - x1_peq
        } else if x0_peq >= x1_base - 1.0 {
            x0_peq - x1_base
        } else {
            0.0 // Se solapan en x: dentro del renglón.
        };
        let cerca_horizontal = hueco_horizontal <= 12.0;
        let corto_o_marcado = n_chars_peq <= 4
            || peq.fragmentos.iter().any(|f| f.desplazamiento != 0.0);
        if despl.abs() >= 1.5
            && despl.abs() <= 0.45 * tam_base
            && mas_pequeno
            && cerca_horizontal
            && corto_o_marcado
        {
            // Funde la pequeña en la base, marcando su desplazamiento.
            let mut movidos = lineas.remove(idx_peq).fragmentos;
            for f in &mut movidos {
                if f.desplazamiento == 0.0 {
                    f.desplazamiento = despl;
                }
            }
            let base_idx = if idx_peq < idx_base { idx_base - 1 } else { idx_base };
            let base_linea = &mut lineas[base_idx];
            base_linea.fragmentos.append(&mut movidos);
            base_linea.fragmentos.sort_by(|a, b| {
                a.x.partial_cmp(&b.x)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            base_linea.x = base_linea.fragmentos.first().map(|f| f.x).unwrap_or(0.0);
            // No se avanza i: la base puede absorber otro desplazado
            // (p. ej. un superíndice y un subíndice en el mismo renglón).
        } else {
            i += 1;
        }
    }
    // Promoción de títulos (v0.33): el árbol de estructura de un PDF
    // etiquetado (p. ej. exportado por PowerPoint) no siempre trae los
    // títulos en su sitio geométrico: en evolución, el título «ÓRGANO
    // ANÁLOGO» (diapositiva 11) viene después de su descripción y el
    // título «TIPOS DE SELECCIÓN NATURAL» (diapositiva 19) después de
    // su lista, aunque geométricamente están arriba. Cuando se ordenó
    // por estructura, una línea cuyos fragmentos son todos de rol
    // H1/H2/H3 (o /Title) sube por encima de las líneas que tiene
    // debajo (base más de 2.5 pt por debajo, la tolerancia de
    // agrupación) y que solapan con ella en x (misma columna). En
    // diseños a dos columnas nada se mueve (la otra columna no solapa
    // en x), y en la rama geométrica el pase es un no-op (las líneas
    // ya vienen ordenadas por y).
    if uso_estructura {
        let es_titulo_rol = |l: &Linea| {
            !l.fragmentos.is_empty()
                && l.fragmentos.iter().all(|f| {
                    matches!(
                        f.rol_estructura,
                        Some(crate::estructura::RolEstructura::H1)
                            | Some(crate::estructura::RolEstructura::H2)
                            | Some(crate::estructura::RolEstructura::H3)
                            | Some(crate::estructura::RolEstructura::Titulo)
                    )
                })
        };
        // Tamaño mediano de los fragmentos de la página y tamaños de
        // sus títulos por rol: el árbol de estructura a veces marca
        // mal el rol (en evolución, «ÓRGANO ANÁLOGO» viene como
        // Parrafo aunque su gemelo «ÓRGANO HOMÓLOGO» es H1, con el
        // mismo tamaño 36). Una línea sin rol de título se reconoce
        // como tal si todos sus fragmentos tienen el mismo tamaño, ese
        // tamaño es mayor que la mediana de la página y coincide con
        // el de un título por rol de la misma página (o es al menos
        // 1.4× la mediana), es corta (≤ 8 palabras) y sus fragmentos
        // son de rol Parrafo/Otro (nunca Caption, Figura, Tabla ni
        // Lista: un pie de figura grande no es un título).
        let mut tamanos: Vec<f32> = lineas
            .iter()
            .flat_map(|l| l.fragmentos.iter().map(|f| f.tamano))
            .collect();
        tamanos.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mediana = if tamanos.is_empty() {
            0.0
        } else {
            tamanos[tamanos.len() / 2]
        };
        let tamanos_titulo: Vec<f32> = lineas
            .iter()
            .filter(|l| es_titulo_rol(l))
            .map(|l| l.tamano)
            .collect();
        let es_titulo = |l: &Linea| {
            if es_titulo_rol(l) {
                return true;
            }
            if l.fragmentos.is_empty() {
                return false;
            }
            let rol_texto = l.fragmentos.iter().all(|f| {
                matches!(
                    f.rol_estructura,
                    None
                        | Some(crate::estructura::RolEstructura::Parrafo)
                        | Some(crate::estructura::RolEstructura::Otro)
                )
            });
            if !rol_texto {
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
            if t_max - t_min > 0.5 || t_max <= mediana + 0.5 {
                return false;
            }
            let palabras: usize = l
                .fragmentos
                .iter()
                .map(|f| f.texto.split_whitespace().count())
                .sum();
            if palabras > 8 {
                return false;
            }
            let como_titulo = tamanos_titulo
                .iter()
                .any(|t| (t_max - *t).abs() <= 0.5);
            como_titulo || t_max >= 1.4 * mediana.max(1.0)
        };
        let rango_x = |l: &Linea| {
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
            (x0, x1)
        };
        let mut i = 1usize;
        while i < lineas.len() {
            if !es_titulo(&lineas[i]) {
                i += 1;
                continue;
            }
            let mut j = i;
            while j > 0 {
                let (tx0, tx1) = rango_x(&lineas[j]);
                let (ax0, ax1) = rango_x(&lineas[j - 1]);
                let debajo = lineas[j - 1].y - lineas[j].y > 2.5;
                let solapa = tx0 < ax1 - 1.0 && ax0 < tx1 - 1.0;
                if debajo && solapa {
                    lineas.swap(j, j - 1);
                    j -= 1;
                } else {
                    break;
                }
            }
            // Las líneas que el título rebasó ya se examinaron; la
            // siguiente sin examinar es la que seguía al título.
            i += 1;
        }
    }
    // (v0.46) Superíndices/subíndices dibujados con Tm (sin Ts):
    // un fragmento pequeño cuya base está desplazada respecto a la
    // de su renglón se marca como desplazado para que el resto del
    // pipeline lo trate como lo que es (ver
    // `marcar_desplazados_en_linea`).
    for linea in &mut lineas {
        marcar_desplazados_en_linea(linea);
    }
    // (v0.46) Desplazados entre renglones: la agrupación por y
    // ancla cada renglón en su primer fragmento, así que un ordinal
    // puede quedar partido entre dos renglones (el "er" de "1er"
    // con "PROMEDIO" y el "1" con "FINAL DE GRADO"): el sufijo se
    // mueve al renglón de su palabra (ver
    // `mover_desplazados_entre_lineas`).
    mover_desplazados_entre_lineas(&mut lineas);
    lineas
}

/// Mueve a la línea vecina los fragmentos pequeños y desplazados
/// que la agrupación por y dejó en otra línea que su palabra
/// (v0.46).
///
/// La agrupación ancla cada renglón en la y de su primer fragmento
/// (tolerancia 2.5 pt): en una fila cuyos fragmentos abarcan más
/// de 2.5 pt — un rótulo en dos líneas ("PROMEDIO" / "FINAL DE
/// GRADO") con un ordinal centrado entre ellas ("1" a 224.98 y
/// "er" a 223.44) — el sufijo cae en el renglón del rótulo y el
/// dígito en el otro, y ningún pase posterior los vuelve a juntar:
/// la celda salía con dos párrafos ("er" y "1") y el Word contaba
/// dos palabras.
///
/// Reglas (universales, no específicas de ningún documento): el
/// mismo criterio por parejas de `marcar_desplazados_en_linea`
/// (corto, ≤ 4 caracteres; más pequeño que su palabra, ≤ 0.85×;
/// base desplazada entre 0.75 pt y 0.45× el tamaño de la palabra;
/// pegado a ella sin hueco de palabra), pero buscando la palabra
/// en las líneas vecinas en y (a menos de 5 pt: el renglón de la
/// palabra está pegado al del sufijo). Solo se mueve el fragmento
/// desplazado; su línea de origen conserva el resto y se elimina
/// si queda vacía. Un renglón aparte está a ≥ 8 pt (la altura de
/// fila más baja) y nunca cumple el desplazamiento, así que no se
/// mueve nada que sea otro renglón.
fn mover_desplazados_entre_lineas(lineas: &mut Vec<Linea>) {
    // (origen, índice del fragmento, destino, desplazamiento)
    let mut movimientos: Vec<(usize, usize, usize, f32)> = Vec::new();
    for i in 0..lineas.len() {
        for k in 0..lineas[i].fragmentos.len() {
            let f = &lineas[i].fragmentos[k];
            if std::env::var_os("NWISH_DEBUG_DESPLAZADOS").is_some()
                && f.texto.trim().chars().count() <= 4
            {
                eprintln!("[despl] linea{i} y={:.1} frag {:?} x={:.1} y={:.1} tam={:.1} despl={:.2}", lineas[i].y, f.texto, f.x, f.y, f.tamano, f.desplazamiento);
            }
            if f.desplazamiento != 0.0 {
                continue;
            }
            let n = f.texto.trim().chars().count();
            if n == 0 || n > 4 {
                continue;
            }
            let mut mejor: Option<(usize, f32)> = None;
            // (v0.80, R107) La palabra base no siempre está en la
            // línea vecina en el vector: en dos columnas las líneas
            // se entrelazan por y y la de la otra columna queda
            // entre el subíndice y su palabra («k» + «ef» en prosa
            // a dos columnas quedaba huérfano bajo la k). Se busca
            // en toda línea a ≤5 pt en y; la guarda de pegado en x
            // sigue decidiendo, así que la otra columna no entra.
            for j in 0..lineas.len() {
                if j == i {
                    continue;
                }
                if (lineas[j].y - lineas[i].y).abs() > 5.0 {
                    continue;
                }
                for g in &lineas[j].fragmentos {
                    if g.desplazamiento != 0.0 || f.tamano > 0.85 * g.tamano {
                        continue;
                    }
                    let despl = f.y - g.y;
                    if despl.abs() < 0.75 || despl.abs() > 0.45 * g.tamano.max(6.0) {
                        continue;
                    }
                    if !pegado_a_palabra(f, g) {
                        continue;
                    }
                    if mejor.map_or(true, |(_, d)| despl.abs() < d) {
                        mejor = Some((j, despl));
                    }
                }
            }
            if let Some((j, despl)) = mejor {
                movimientos.push((i, k, j, despl));
            }
        }
    }
    if movimientos.is_empty() {
        return;
    }
    // (v0.78, R93) Cadena: los glifos pegados a un fragmento que
    // se mueve, con su mismo tamaño y base, son el resto del mismo
    // afijo (subíndice de palabra entera glifo a glifo) y se mueven
    // con él; sin esto solo viajaba el primer glifo y el resto
    // quedaba como renglón suelto.
    loop {
        let mut extra: Vec<(usize, usize, usize, f32)> = Vec::new();
        for i in 0..lineas.len() {
            for k in 0..lineas[i].fragmentos.len() {
                if movimientos.iter().any(|(oi, ok, _, _)| *oi == i && *ok == k) {
                    continue;
                }
                let f = &lineas[i].fragmentos[k];
                if f.desplazamiento != 0.0 || f.texto.trim().chars().count() > 4 {
                    continue;
                }
                for (oi, ok, destino, despl) in &movimientos {
                    if *oi != i {
                        continue;
                    }
                    let g = &lineas[i].fragmentos[*ok];
                    if (f.tamano - g.tamano).abs() <= 0.6
                        && (f.y - g.y).abs() <= 0.75
                        && pegado_a_palabra(f, g)
                    {
                        extra.push((i, k, *destino, *despl));
                        break;
                    }
                }
            }
        }
        if extra.is_empty() {
            break;
        }
        movimientos.extend(extra);
    }
    // Se retira primero (línea de origen descendente y, dentro de
    // ella, índice descendente: los índices recogidos siguen
    // valiendo) y se inserta después; las líneas que quedan vacías
    // se eliminan al final.
    let mut ordenados = movimientos;
    ordenados.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    let mut insertar: Vec<(usize, Fragmento)> = Vec::new();
    for (i, k, j, despl) in ordenados {
        let mut f = lineas[i].fragmentos.remove(k);
        f.desplazamiento = despl;
        insertar.push((j, f));
    }
    for (j, f) in insertar {
        lineas[j].fragmentos.push(f);
        lineas[j].fragmentos.sort_by(|a, b| {
            a.x.partial_cmp(&b.x)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        lineas[j].x = lineas[j]
            .fragmentos
            .iter()
            .map(|f| f.x)
            .fold(f32::INFINITY, f32::min);
    }
    lineas.retain(|l| !l.fragmentos.is_empty());
}

/// Hueco fin-a-inicio entre dos fragmentos que se siguen en x
/// (v0.46): la distancia entre el final de uno y el inicio del
/// otro cuando van pegados en la misma palabra. Devuelve None si se
/// solapan más de 0,5 pt: dos fragmentos apilados (renglones
/// distintos que empiezan en la misma x) no son una palabra, aunque
/// el hueco medido contra el rectángulo del grupo sea 0. El solape
/// de hasta 0,5 pt es kerning y cuenta como pegado (hueco 0).
pub(crate) fn hueco_pegado(f: &Fragmento, g: &Fragmento) -> Option<f32> {
    if f.x >= g.x + g.ancho - 0.5 {
        Some((f.x - (g.x + g.ancho)).max(0.0))
    } else if g.x >= f.x + f.ancho - 0.5 {
        Some((g.x - (f.x + f.ancho)).max(0.0))
    } else {
        None
    }
}

/// ¿Va `f` pegado a su palabra `g` (sin hueco de palabra)?
/// El umbral es 0,1× el menor de los dos tamaños (el mismo umbral
/// de espacio de `corridas`): un hueco de 2 pt es un espacio a 10 pt
/// aunque sea nada a 30 pt.
pub(crate) fn pegado_a_palabra(f: &Fragmento, g: &Fragmento) -> bool {
    match hueco_pegado(f, g) {
        Some(h) => h <= 0.1 * f.tamano.min(g.tamano).max(6.0),
        None => false,
    }
}

/// Marca como desplazados (superíndice/subíndice) los fragmentos
/// pequeños de una línea cuya línea base difiere de la de su propia
/// palabra (v0.46).
///
/// Un exportador (Illustrator) dibuja el sufijo de un ordinal
/// ("1" + "er", "2" + "do", "3" + "er") como dos fragmentos: el
/// número a tamaño normal y el sufijo más pequeño y con la base
/// elevada 1-3 pt, con Tm y sin el operador Ts — así que el
/// fragmento llega con `desplazamiento == 0.0` y nada lo distingue
/// de un renglón propio: `sublineas_de_linea` lo separaba en su
/// propio párrafo de celda (el Word contaba "1" + "er" como dos
/// palabras y el título salía partido) y `corridas` lo escribía a
/// tamaño pequeño sobre la línea base, sin elevarlo.
///
/// Reglas (universales, no específicas de ningún documento):
/// - Por parejas, no por renglón: el sufijo se compara con el
///   fragmento al que va pegado, no con la base modal del renglón.
///   La base modal falla cuando otro texto comparte la y del
///   sufijo (el sufijo parece texto base y su dígito un subíndice
///   sin pegar: no se marcaba ninguno) y cuando el sufijo es más
///   ancho que su dígito ("2do": marcaba el dígito como subíndice).
/// - Solo fragmentos cortos (≤ 4 caracteres: un sufijo de ordinal,
///   un marcador de nota, "º"/"ª"): un fragmento largo desplazado
///   es otro renglón, no un afijo.
/// - Solo si es más pequeño que su palabra (≤ 0.85× el tamaño del
///   vecino) y su base difiere entre 0.75 pt (por debajo es ruido
///   de medida, el mismo umbral que `corridas`) y 0.45× el tamaño
///   del vecino (el mismo tope del pase de fusión de líneas
///   desplazadas).
/// - Solo si va pegado a su palabra: sin hueco de palabra con el
///   vecino (solape o hueco ≤ 0.1× el tamaño del vecino, el umbral
///   de espacio de `corridas`); un renglón aparte empieza lejos de
///   la palabra anterior. Si varios vecinos valen, manda el más
///   cercano en y.
/// El desplazamiento se guarda con el mismo signo que el pase de
/// fusión (`f.y - y_vecino`: negativo = elevado = superíndice), así
/// que `corridas` lo emite con vertAlign, `partir_lineas_tamano_mixto`
/// lo ignora al partir y `sublineas_de_linea` lo funde en su renglón.
fn marcar_desplazados_en_linea(linea: &mut Linea) {
    if linea.fragmentos.len() < 2 {
        return;
    }
    let mut marcas: Vec<(usize, f32)> = Vec::new();
    for k in 0..linea.fragmentos.len() {
        let f = &linea.fragmentos[k];
        if f.desplazamiento != 0.0 {
            continue;
        }
        let n = f.texto.trim().chars().count();
        if n == 0 || n > 4 {
            continue;
        }
        let mut mejor: Option<(usize, f32)> = None;
        for (j, g) in linea.fragmentos.iter().enumerate() {
            if j == k || g.desplazamiento != 0.0 {
                continue;
            }
            if f.tamano > 0.85 * g.tamano {
                continue;
            }
            let despl = f.y - g.y;
            if despl.abs() < 0.75 || despl.abs() > 0.45 * g.tamano.max(6.0) {
                continue;
            }
            if !pegado_a_palabra(f, g) {
                continue;
            }
            if mejor.map_or(true, |(_, d)| despl.abs() < d) {
                mejor = Some((j, despl.abs()));
            }
        }
        if let Some((j, _)) = mejor {
            marcas.push((k, linea.fragmentos[k].y - linea.fragmentos[j].y));
        }
    }
    for (k, despl) in marcas {
        linea.fragmentos[k].desplazamiento = despl;
    }
    // (v0.78, R93) Cadena de glifos desplazados: qué pasa — un
    // superíndice de varios glifos («−3» en kg·m−3) o un subíndice
    // de palabra entera («perdido» en q_perdido) llega glifo a
    // glifo; solo el primer glifo va pegado a la palabra base y se
    // marcaba, el resto quedaba a tamaño pequeño sobre la base sin
    // vertAlign o se perdía en otro renglón. Por qué la guarda es
    // general: un glifo corto, del mismo tamaño y la misma base
    // que un vecino ya marcado y pegado a él es parte del mismo
    // afijo desplazado, no texto nuevo; se propaga en cadena.
    loop {
        let mut nuevas: Vec<(usize, f32)> = Vec::new();
        for k in 0..linea.fragmentos.len() {
            let f = &linea.fragmentos[k];
            if f.desplazamiento != 0.0 || f.texto.trim().chars().count() > 4 {
                continue;
            }
            for (j, g) in linea.fragmentos.iter().enumerate() {
                if j == k || g.desplazamiento == 0.0 {
                    continue;
                }
                if (f.tamano - g.tamano).abs() <= 0.6
                    && (f.y - g.y).abs() <= 0.75
                    && pegado_a_palabra(f, g)
                {
                    nuevas.push((k, g.desplazamiento));
                    break;
                }
            }
        }
        if nuevas.is_empty() {
            break;
        }
        for (k, despl) in nuevas {
            linea.fragmentos[k].desplazamiento = despl;
        }
    }
}

/// ¿Es un glifo sin decodificar o de control (v0.37)? Un fragmento
/// que solo trae estos caracteres no dice nada: el U+FFFD es el
/// hueco que deja un glifo cuya fuente no trae ToUnicode (en
/// Planetas, un símbolo tras la viñeta del título "Mercurio" que
/// impedía detectar la viñeta y pegaba el título al anterior).
fn es_basura_fragmento(texto: &str) -> bool {
    !texto.is_empty()
        && texto
            .chars()
            .all(|c| c == '\u{fffd}' || c.is_control())
}

/// ¿Es un carácter de viñeta de los que reconoce `marcador_de_linea`
/// (reconstruccion.rs)? Una racha inicial de estos caracteres es el
/// marcador de un ítem de lista, no contenido.
fn es_marcador_viñeta(c: char) -> bool {
    matches!(
        c,
        '•' | '◦' | '▪' | '▸' | '–' | '—' | '-' | '*' | '·' | '\u{f0b7}' | '\u{f0a7}'
    )
}

/// Parte una línea de título con dos tamaños de fuente en sub-líneas
/// por cambio de tamaño (v0.37, Planetas).
///
/// Un renglón que mezcla un título grande y un subtítulo o nombre
/// más pequeño en la misma línea base ("TÍTULO GRANDE subtítulo" o
/// "◆Mercurio": viñeta de 17 pt + nombre de 11,3 pt) no es un solo
/// párrafo: cada racha de tamaño es su propio párrafo. Sin partirla,
/// la agrupación de párrafos la pegaba a la línea anterior cuando
/// coincidían el tamaño mayor y la cercanía (el título del documento
/// "PLANETAS DEL SISTEMA SOLAR" a 17 pt se tragaba la línea
/// "◆Mercurio", porque su tamaño mayor también era 17 pt).
///
/// Reglas (universales, no específicas de ningún documento):
/// - Solo líneas de título (tamaño mayor >= 13 pt, el umbral de
///   título de la reconstrucción) y solo fragmentos sobre la línea
///   base (desplazamiento 0): un superíndice o subíndice pequeño no
///   parte su renglón, y el cuerpo (< 13 pt) nunca se parte.
/// - Las líneas con capitular no se tocan: la letra grande inicial
///   es la capitular del párrafo, no otro título.
/// - Las líneas con campos de formulario no se tocan: la etiqueta
///   y su valor (control w:sdt) van juntos en el mismo párrafo.
/// - Un cambio de tamaño solo parte si hay un hueco de palabra
///   entre los fragmentos (mismo umbral que `corridas` para el
///   espacio): sin hueco son la misma palabra (la "S" inicial de
///   "SOLITUDE" es más grande que "OLITUDE", pero es una sola
///   palabra, no dos títulos).
/// - Una racha inicial de solo símbolos que empieza por una viñeta
///   se reintegra al inicio de la primera racha con texto: es el
///   marcador del ítem (así "◆Mercurio" sigue siendo un ítem de
///   lista, como sus hermanos). Las demás rachas sin letras ni
///   dígitos se descartan (decoración, no contenido).
/// - Los fragmentos de solo U+FFFD/control se descartan: son glifos
///   sin decodificar, y uno de ellos es el que impedía detectar la
///   viñeta de "Mercurio".
/// - Cada sub-línea lleva su propio tamaño mayor (el de su racha),
///   así que su estilo de título sale de su texto, no del vecino.
/// ¿Empieza `texto` por un número de sección (N. / N.N. / N.N.N.,
/// 1–3 componentes)? (v0.62, R24)
fn empieza_por_numero_seccion(texto: &str) -> bool {
    let primer = match texto.split_whitespace().next() {
        Some(t) => t,
        None => return false,
    };
    if !primer.ends_with('.') {
        return false;
    }
    let sin_punto = &primer[..primer.len() - 1];
    if sin_punto.is_empty() {
        return false;
    }
    let grupos: Vec<&str> = sin_punto.split('.').collect();
    (1..=3).contains(&grupos.len())
        && grupos.iter().all(|g| {
            !g.is_empty() && g.len() <= 3 && g.bytes().all(|b| b.is_ascii_digit())
        })
}

/// Puerta O (v0.62, R24): parte una línea por su encabezado
/// numerado inicial aunque el tamaño mayor no llegue al umbral de
/// título. La primera parte es un encabezado numerado (empieza por
/// N. / N.N., toda en negrita, ≥2 palabras) y el resto es cuerpo
/// más pequeño con hueco de palabra entre ambos: el salto real es
/// de 2,0 pt, exactamente la tolerancia de tamaño, así que ni la
/// puerta de título ni las rachas lo ven («4. OmniDocBench
/// Evaluation Methodology» 12 pt + «Reading Order Extraction.»
/// 10 pt). El salto se mide contra el máximo del prefijo con
/// umbral 1,0 pt (no la tolerancia de 2,0): con las guardas de
/// marcador + negrita + ≥2 palabras, un salto menor no es título.
/// Devuelve (encabezado, cuerpo) o None.
fn partir_por_encabezado_numerado(
    limpios: &[Fragmento],
    config: &Config,
) -> Option<(Vec<Fragmento>, Vec<Fragmento>)> {
    let mut tam_max = 0.0f32;
    let mut prev_base: Option<&Fragmento> = None;
    for (i, f) in limpios.iter().enumerate() {
        if f.desplazamiento != 0.0 {
            continue; // superíndices: no abren el corte ni cuentan.
        }
        if f.tamano > tam_max {
            tam_max = f.tamano;
        }
        if let Some(prev) = prev_base {
            let cae = f.tamano < tam_max - 1.0
                && hueco_entre(prev, f) > config.espacio_factor * f.tamano;
            if cae {
                let antes = &limpios[..i];
                let despues = &limpios[i..];
                let texto_antes: String = antes
                    .iter()
                    .map(|g| g.texto.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                if !empieza_por_numero_seccion(&texto_antes) {
                    return None;
                }
                if texto_antes.split_whitespace().count() < 2 {
                    return None; // el marcador solo («1.») no parte.
                }
                let todo_negrita = antes
                    .iter()
                    .filter(|g| g.desplazamiento == 0.0 && !g.texto.trim().is_empty())
                    .all(|g| g.negrita);
                if !todo_negrita {
                    return None;
                }
                if !despues
                    .iter()
                    .any(|g| g.texto.chars().any(|c| c.is_alphanumeric()))
                {
                    return None;
                }
                return Some((antes.to_vec(), despues.to_vec()));
            }
        }
        prev_base = Some(f);
    }
    None
}

pub(crate) fn partir_lineas_tamano_mixto(lineas: &[Linea], config: &Config) -> Vec<Linea> {
    // (v0.42) Umbrales en `Config` (antes consts locales de este fn).
    let umbral_titulo = config.titulo_umbral_pt;
    let tol_tamano = config.titulo_tol_tamano_pt;
    let mut salida: Vec<Linea> = Vec::new();
    for linea in lineas {
        // Capitular: la letra grande es del párrafo, no otro título.
        if linea.capitular.is_some() {
            salida.push(linea.clone());
            continue;
        }
        // Campo de formulario: la etiqueta y su valor van juntos (el
        // valor es un control de contenido w:sdt); partirlos deja el
        // valor solo en su párrafo y rompe la asociación.
        if linea
            .fragmentos
            .iter()
            .any(|f| f.campo_formulario.is_some())
        {
            salida.push(linea.clone());
            continue;
        }
        // Primero se quita la basura (U+FFFD/control): son glifos
        // sin decodificar y no cuentan para el tamaño ni para los
        // huecos (en Planetas, uno de ellos se solapaba con el
        // nombre y tapaba el espacio tras la viñeta).
        let limpios: Vec<Fragmento> = linea
            .fragmentos
            .iter()
            .filter(|f| !es_basura_fragmento(&f.texto))
            .cloned()
            .collect();
        // Tamaños sobre la línea base (los desplazados no cuentan:
        // un superíndice no parte su renglón).
        let en_base = limpios
            .iter()
            .filter(|f| f.desplazamiento == 0.0)
            .map(|f| f.tamano);
        let t_min = en_base.clone().fold(f32::INFINITY, f32::min);
        let t_max = en_base.fold(0.0f32, f32::max);
        if !(t_max >= umbral_titulo && t_max - t_min > tol_tamano) {
            // Puerta O (v0.62, R24): encabezado numerado inicial
            // por debajo del umbral de título (ver
            // `partir_por_encabezado_numerado`).
            if let Some((antes, despues)) = partir_por_encabezado_numerado(&limpios, config) {
                for parte in [antes, despues] {
                    let tam = parte
                        .iter()
                        .map(|f| f.tamano)
                        .fold(0.0f32, f32::max);
                    let x = parte
                        .iter()
                        .map(|f| f.x)
                        .fold(f32::INFINITY, f32::min);
                    salida.push(Linea {
                        fragmentos: parte,
                        x: if x.is_finite() { x } else { linea.x },
                        y: linea.y,
                        tamano: tam,
                        capitular: None,
                    });
                }
                continue;
            }
            salida.push(linea.clone());
            continue;
        }
        // Rachas consecutivas de tamaño parecido (tolerancia 2 pt
        // desde el primer fragmento de la racha). Un cambio de
        // tamaño solo abre racha si hay un hueco de palabra entre
        // los fragmentos: sin hueco son la misma palabra.
        let mut rachas: Vec<Vec<Fragmento>> = Vec::new();
        for frag in &limpios {
            // Los desplazados van con la racha que les toca por
            // posición (no abren racha propia).
            let abre = match rachas.last() {
                Some(r) if !r.is_empty() => {
                    let t_ref = r[0].tamano;
                    let prev = &r[r.len() - 1];
                    frag.desplazamiento == 0.0
                        && (frag.tamano - t_ref).abs() > tol_tamano
                        && hueco_entre(prev, frag) > config.espacio_factor * frag.tamano
                }
                _ => false,
            };
            if abre || rachas.is_empty() {
                rachas.push(vec![frag.clone()]);
            } else if let Some(r) = rachas.last_mut() {
                r.push(frag.clone());
            }
        }
        let tiene_texto = |racha: &[Fragmento]| {
            racha
                .iter()
                .any(|f| f.texto.chars().any(|c| c.is_alphanumeric()))
        };
        // Racha inicial de solo símbolos que empieza por viñeta: es
        // el marcador del ítem; se reintegra a la primera racha con
        // texto (si no hay texto después, se descarta con el resto).
        let mut marcador: Vec<Fragmento> = Vec::new();
        if let Some(primera) = rachas.first() {
            if !tiene_texto(primera) {
                let empieza_viñeta = primera
                    .iter()
                    .flat_map(|f| f.texto.chars())
                    .find(|c| !c.is_whitespace())
                    .map(es_marcador_viñeta)
                    .unwrap_or(false);
                if empieza_viñeta {
                    marcador = rachas.remove(0);
                }
            }
        }
        let mut hechas = 0usize;
        for mut racha in rachas {
            if !tiene_texto(&racha) {
                continue; // decoración sin letras: no es contenido.
            }
            if hechas == 0 && !marcador.is_empty() {
                let mut con_marcador = marcador.clone();
                con_marcador.append(&mut racha);
                racha = con_marcador;
            }
            let tam = racha
                .iter()
                .map(|f| f.tamano)
                .fold(0.0f32, f32::max);
            let x = racha
                .iter()
                .map(|f| f.x)
                .fold(f32::INFINITY, f32::min);
            salida.push(Linea {
                fragmentos: racha,
                x: if x.is_finite() { x } else { linea.x },
                y: linea.y,
                tamano: tam,
                capitular: None,
            });
            hechas += 1;
        }
        // Si ninguna racha tenía texto (línea de solo símbolos), la
        // línea se conserva tal cual menos la basura: una fila de
        // símbolos decorativos no es un título pegado.
        if hechas == 0 && !limpios.is_empty() {
            salida.push(Linea {
                fragmentos: limpios,
                x: linea.x,
                y: linea.y,
                tamano: linea.tamano,
                capitular: None,
            });
        }
    }
    salida
}

/// Divide una línea en segmentos por huecos horizontales grandes.
pub(crate) fn segmentos_de_linea(linea: &Linea, hueco_min: f32) -> Vec<(f32, Vec<Fragmento>)> {
    let mut segmentos: Vec<(f32, Vec<Fragmento>)> = Vec::new();
    for frag in &linea.fragmentos {
        let hueco = match segmentos.last() {
            Some((_, fs)) => {
                let prev = fs.last().unwrap();
                frag.x - (prev.x + prev.ancho)
            }
            None => 0.0,
        };
        if hueco > hueco_min {
            segmentos.push((frag.x, vec![frag.clone()]));
        } else if let Some((_, fs)) = segmentos.last_mut() {
            fs.push(frag.clone());
        } else {
            segmentos.push((frag.x, vec![frag.clone()]));
        }
    }
    segmentos
}

/// Agrupa valores x en racimos con tolerancia.
pub(crate) fn racimos(mut valores: Vec<f32>, tolerancia: f32) -> Vec<f32> {
    valores.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<f32> = Vec::new();
    for v in valores {
        match out.last() {
            Some(ult) if (v - *ult).abs() <= tolerancia => {
                // Promedia con el racimo existente.
                let n = out.len();
                out[n - 1] = (*ult + v) / 2.0;
            }
            _ => out.push(v),
        }
    }
    out
}

/// Texto de una línea: fragmentos unidos con espacios por huecos.
/// Como en `Linea::corridas`, un hueco solo es un espacio si mide
/// como un espacio real (> 0.1× el tamaño de fuente): los pedazos de
/// una misma palabra que el exportador parte en el TJ quedan con un
/// hueco de décimas de punto que no es un espacio. (Medido: con 0.2×
/// se unían espacios reales en títulos grandes, como
/// "SELECCIÓNNATURAL"; con 0.05× se volvían a partir palabras,
/// como "(Evolución Convergente)".)
pub(crate) fn texto_linea(linea: &Linea, config: &Config) -> String {
    // (v0.52, W1) Igual que en corridas: el tracking se resta del hueco.
    let seguimiento = seguimiento_linea(&linea.fragmentos);
    let mut s = String::new();
    for (k, frag) in linea.fragmentos.iter().enumerate() {
        if k > 0 {
            let prev = &linea.fragmentos[k - 1];
            if hueco_entre(prev, frag)
                > seguimiento + config.espacio_factor * frag.tamano
                && !s.ends_with(char::is_whitespace)
            {
                s.push(' ');
            }
        }
        // (v0.52, W1) Dos espacios de glifo seguidos son uno solo.
        if frag.texto.trim().is_empty() && s.ends_with(char::is_whitespace) {
            continue;
        }
        s.push_str(&frag.texto);
    }
    s
}

#[cfg(test)]
mod pruebas_lineas {
    use super::*;
    use crate::pdf_entrada::Fragmento;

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

    #[test]
    fn r83_tracking_etiqueta_letra_a_letra() {
        // Etiqueta con tracking: letras sueltas con hueco regular
        // de 1,5 pt a 10 pt; la corrida lleva el espaciado medido.
        // Una palabra normal letra a letra sin hueco no lo lleva.
        let letras = ["A", "B", "R", "A", "H", "Á", "N"];
        let mut frags = Vec::new();
        let mut x = 54.0;
        for l in letras {
            frags.push(fragmento(l, x, 50.0, 10.0, 6.0));
            x += 7.5;
        }
        let linea = Linea { fragmentos: frags, x: 54.0, y: 50.0, tamano: 10.0, capitular: None };
        let corridas = linea.corridas(&Config::default());
        assert_eq!(corridas.len(), 1);
        assert!((corridas[0].espaciado_letra_pt - 1.5).abs() < 0.01, "{:?}", corridas[0].espaciado_letra_pt);
        let mut frags = Vec::new();
        let mut x = 54.0;
        for l in letras {
            frags.push(fragmento(l, x, 50.0, 10.0, 6.0));
            x += 6.1;
        }
        let linea = Linea { fragmentos: frags, x: 54.0, y: 50.0, tamano: 10.0, capitular: None };
        let corridas = linea.corridas(&Config::default());
        assert!(corridas.iter().all(|c| c.espaciado_letra_pt == 0.0));
    }

    #[test]
    fn agrupar_lineas_une_misma_base() {
        let frags = vec![
            fragmento("Hola", 10.0, 100.0, 12.0, 30.0),
            fragmento("mundo", 45.0, 100.0, 12.0, 30.0),
        ];
        let lineas = agrupar_lineas(&frags, 792.0);
        assert_eq!(lineas.len(), 1);
        assert_eq!(texto_linea(&lineas[0], &Config::default()), "Hola mundo");
    }

    fn texto_corridas(linea: &Linea) -> String {
        linea
            .corridas(&Config::default())
            .iter()
            .map(|c| c.texto.as_str())
            .collect()
    }

    #[test]
    fn corridas_conserva_espacio_de_glifo() {
        // (v0.52, W1) Un fragmento de solo espacios (glifo de espacio
        // dibujado como su propio Tj) es el espacio entre las
        // palabras: el hueco al glifo (0,5 pt) no llega al umbral
        // (0,1 × 12 pt), así que sin el fragmento saldría "Quéle".
        let linea = Linea {
            fragmentos: vec![
                fragmento("Qué", 10.0, 100.0, 12.0, 20.0),
                fragmento(" ", 30.5, 100.0, 12.0, 3.0),
                fragmento("le", 34.0, 100.0, 12.0, 10.0),
            ],
            x: 10.0,
            y: 100.0,
            tamano: 12.0,
            capitular: None,
        };
        assert_eq!(texto_corridas(&linea), "Qué le");
    }

    #[test]
    fn corridas_colapsa_dos_espacios_de_glifo() {
        // (v0.52, W1) Dos glifos de espacio seguidos son un solo
        // espacio, como ya hacía colapsar_espacios dentro de un
        // fragmento.
        let linea = Linea {
            fragmentos: vec![
                fragmento("Qué", 10.0, 100.0, 12.0, 20.0),
                fragmento(" ", 30.5, 100.0, 12.0, 3.0),
                fragmento(" ", 33.5, 100.0, 12.0, 3.0),
                fragmento("le", 37.0, 100.0, 12.0, 10.0),
            ],
            x: 10.0,
            y: 100.0,
            tamano: 12.0,
            capitular: None,
        };
        assert_eq!(texto_corridas(&linea), "Qué le");
    }

    #[test]
    fn corridas_no_parte_letras_con_tracking() {
        // (v0.52, W1) Cabecera con tracking (Skia/Chromium): cada
        // hueco entre letras mide 2,25 pt a 8,25 pt, por encima del
        // umbral (0,1×), pero es tracking, no un espacio: el menor
        // hueco de la línea es el tracking y se resta. El espacio
        // entre palabras lo aporta el glifo de espacio.
        let linea = Linea {
            fragmentos: vec![
                fragmento("A", 10.0, 100.0, 8.25, 5.0),
                fragmento("B", 17.25, 100.0, 8.25, 5.0),
                fragmento(" ", 24.5, 100.0, 8.25, 2.3),
                fragmento("C", 29.05, 100.0, 8.25, 5.0),
                fragmento("D", 36.3, 100.0, 8.25, 5.0),
            ],
            x: 10.0,
            y: 100.0,
            tamano: 8.25,
            capitular: None,
        };
        assert_eq!(texto_corridas(&linea), "AB CD");
    }

    #[test]
    fn seguimiento_solo_con_espacio_de_glifo() {
        // (v0.52, W1) Sin glifo de espacio, los huecos SON los
        // espacios (regla v0.32): el tracking es 0 y "Hola mundo"
        // sigue partiéndose por el hueco.
        let linea = Linea {
            fragmentos: vec![
                fragmento("Hola", 10.0, 100.0, 12.0, 20.0),
                fragmento("mundo", 45.0, 100.0, 12.0, 30.0),
            ],
            x: 10.0,
            y: 100.0,
            tamano: 12.0,
            capitular: None,
        };
        assert_eq!(seguimiento_linea(&linea.fragmentos), 0.0);
        assert_eq!(texto_corridas(&linea), "Hola mundo");
    }

    #[test]
    fn agrupar_lineas_conserva_espacio_de_glifo() {
        // (v0.52, W1) El fragmento de solo espacios sobrevive a la
        // agrupación en líneas: sin él, la línea salía "AB".
        let frags = vec![
            fragmento("A", 10.0, 100.0, 12.0, 8.0),
            fragmento(" ", 18.5, 100.0, 12.0, 3.0),
            fragmento("B", 22.0, 100.0, 12.0, 8.0),
        ];
        let lineas = agrupar_lineas(&frags, 792.0);
        assert_eq!(lineas.len(), 1);
        assert_eq!(texto_linea(&lineas[0], &Config::default()), "A B");
    }

    #[test]
    fn mover_desplazados_une_ordinal_partido_entre_renglones() {
        // (v0.46) El "er" de "1er" cayó en el renglón de "PROMEDIO"
        // y el "1" en el de "FINAL DE GRADO": el sufijo se mueve al
        // renglón de su dígito con su desplazamiento.
        let mut lineas = vec![
            Linea {
                fragmentos: vec![
                    fragmento("PROMEDIO", 431.07, 221.85, 3.86, 20.56),
                    fragmento("er", 46.98, 223.44, 2.70, 2.64),
                ],
                x: 46.98,
                y: 221.85,
                tamano: 3.86,
                capitular: None,
            },
            Linea {
                fragmentos: vec![
                    fragmento("1", 44.33, 224.98, 4.64, 2.65),
                    fragmento("FINAL DE GRADO", 425.73, 226.49, 3.86, 31.25),
                ],
                x: 44.33,
                y: 224.98,
                tamano: 4.64,
                capitular: None,
            },
        ];
        mover_desplazados_entre_lineas(&mut lineas);
        assert_eq!(lineas.len(), 2);
        assert_eq!(lineas[0].fragmentos.len(), 1);
        assert_eq!(lineas[0].fragmentos[0].texto, "PROMEDIO");
        let textos: Vec<&str> = lineas[1]
            .fragmentos
            .iter()
            .map(|f| f.texto.as_str())
            .collect();
        assert_eq!(textos, vec!["1", "er", "FINAL DE GRADO"]);
        let er = lineas[1]
            .fragmentos
            .iter()
            .find(|f| f.texto == "er")
            .unwrap();
        assert!((er.desplazamiento + 1.54).abs() < 0.01);
    }

    #[test]
    fn mover_desplazados_no_mueve_renglon_aparte() {
        // Dos renglones a 12 pt: el fragmento pequeño del segundo
        // no se mueve al primero.
        let mut lineas = vec![
            Linea {
                fragmentos: vec![fragmento("Palabra", 10.0, 100.0, 10.0, 40.0)],
                x: 10.0,
                y: 100.0,
                tamano: 10.0,
                capitular: None,
            },
            Linea {
                fragmentos: vec![fragmento("er", 52.0, 112.0, 6.0, 10.0)],
                x: 52.0,
                y: 112.0,
                tamano: 6.0,
                capitular: None,
            },
        ];
        mover_desplazados_entre_lineas(&mut lineas);
        assert_eq!(lineas.len(), 2);
        assert_eq!(lineas[1].fragmentos.len(), 1);
        assert!((lineas[1].fragmentos[0].desplazamiento).abs() < 0.001);
    }

    #[test]
    fn mover_desplazados_busca_tras_la_otra_columna() {
        // (v0.80, R107) Dos columnas entrelazadas por y: entre el
        // subíndice «ef» y su palabra «k» queda la línea de la
        // otra columna en el vector; el afijo se mueve igual.
        let mut lineas = vec![
            Linea {
                fragmentos: vec![
                    fragmento("efectiva", 126.0, 672.0, 10.5, 33.0),
                    fragmento("k", 164.0, 672.0, 10.5, 4.7),
                    fragmento("se", 179.0, 672.0, 10.5, 8.7),
                ],
                x: 126.0,
                y: 672.0,
                tamano: 10.5,
                capitular: None,
            },
            Linea {
                fragmentos: vec![fragmento("otra columna", 309.0, 673.0, 10.5, 60.0)],
                x: 309.0,
                y: 673.0,
                tamano: 10.5,
                capitular: None,
            },
            Linea {
                fragmentos: vec![fragmento("ef", 168.7, 675.0, 8.7, 6.8)],
                x: 168.7,
                y: 675.0,
                tamano: 8.7,
                capitular: None,
            },
        ];
        mover_desplazados_entre_lineas(&mut lineas);
        assert_eq!(lineas.len(), 2, "la línea del subíndice desaparece");
        let ef = lineas[0]
            .fragmentos
            .iter()
            .find(|f| f.texto == "ef")
            .expect("ef va con su palabra");
        assert!((ef.desplazamiento - 3.0).abs() < 0.01);
    }

    #[test]
    fn marcar_desplazados_con_vecino_a_la_misma_y() {
        // (v0.46) Otro texto comparte la y del sufijo ("CIENTÍFICO"
        // a la misma y que el "er" de "1er"): la base modal del
        // renglón sería la del sufijo y no se marcaba nada; por
        // parejas, el "er" se marca contra su dígito y el resto no.
        let mut linea = Linea {
            fragmentos: vec![
                fragmento("1", 44.33, 224.98, 4.64, 2.65),
                fragmento("er", 46.98, 223.44, 2.70, 2.64),
                fragmento("CIENTÍFICO", 100.0, 223.44, 9.0, 50.0),
            ],
            x: 44.33,
            y: 224.98,
            tamano: 9.0,
            capitular: None,
        };
        marcar_desplazados_en_linea(&mut linea);
        assert!((linea.fragmentos[0].desplazamiento).abs() < 0.001);
        assert!((linea.fragmentos[1].desplazamiento + 1.54).abs() < 0.01);
        assert!((linea.fragmentos[2].desplazamiento).abs() < 0.001);
    }

    #[test]
    fn marcar_desplazados_sufijo_mas_ancho_que_digito() {
        // (v0.46) "2do": el sufijo es más ancho que el dígito; se
        // marca el sufijo como superíndice, no el dígito como
        // subíndice.
        let mut linea = Linea {
            fragmentos: vec![
                fragmento("2", 43.95, 241.19, 4.64, 2.65),
                fragmento("do", 46.60, 239.65, 2.70, 3.30),
            ],
            x: 43.95,
            y: 241.19,
            tamano: 4.64,
            capitular: None,
        };
        marcar_desplazados_en_linea(&mut linea);
        assert!((linea.fragmentos[0].desplazamiento).abs() < 0.001);
        assert!((linea.fragmentos[1].desplazamiento + 1.54).abs() < 0.01);
    }

    #[test]
    fn marcar_desplazados_marca_sufijo_ordinal() {
        // (v0.46) "1" + "er" elevado sin Ts, como lo dibuja
        // Illustrator: el sufijo se marca con su desplazamiento
        // (negativo = elevado) y la base queda en 0.
        let mut linea = Linea {
            fragmentos: vec![
                fragmento("1", 253.11, 137.13, 6.18, 3.54),
                fragmento("er", 256.65, 135.07, 3.60, 3.52),
                fragmento("GRADO", 261.0, 137.13, 6.18, 30.0),
            ],
            x: 253.11,
            y: 137.13,
            tamano: 6.18,
            capitular: None,
        };
        marcar_desplazados_en_linea(&mut linea);
        assert!((linea.fragmentos[0].desplazamiento).abs() < 0.001);
        assert!((linea.fragmentos[1].desplazamiento + 2.06).abs() < 0.01);
        assert!((linea.fragmentos[2].desplazamiento).abs() < 0.001);
    }

    #[test]
    fn marcar_desplazados_no_marca_renglon_aparte() {
        // Un fragmento pequeño y elevado pero lejos en horizontal
        // es otro renglón, no un sufijo: no se marca.
        let mut linea = Linea {
            fragmentos: vec![
                fragmento("1", 10.0, 100.0, 8.0, 3.5),
                fragmento("er", 50.0, 98.0, 4.6, 3.5),
            ],
            x: 10.0,
            y: 100.0,
            tamano: 8.0,
            capitular: None,
        };
        marcar_desplazados_en_linea(&mut linea);
        assert!((linea.fragmentos[1].desplazamiento).abs() < 0.001);
    }

    #[test]
    fn agrupar_lineas_marca_sufijo_ordinal() {
        let frags = vec![
            fragmento("1", 253.11, 137.13, 6.18, 3.54),
            fragmento("er", 256.65, 135.07, 3.60, 3.52),
            fragmento("GRADO", 261.0, 137.13, 6.18, 30.0),
        ];
        let lineas = agrupar_lineas(&frags, 792.0);
        assert_eq!(lineas.len(), 1);
        let er = lineas[0]
            .fragmentos
            .iter()
            .find(|f| f.texto == "er")
            .unwrap();
        assert!(er.desplazamiento < -1.0);
    }

    #[test]
    fn agrupar_lineas_no_funde_renglon_largo_como_superindice() {
        // (v0.47, WB-2) Un renglón largo con interlineado apretado
        // no es un superíndice: la tabla estelar del Cosmos
        // («Menos de 3.500 grados», 5,5 pt, a pocos puntos de su
        // vecino) se fusionaba como superíndice y en Word salía
        // solapada sobre su propio renglón.
        let frags = vec![
            fragmento(
                "una línea larga de cuerpo que ocupa casi todo el ancho",
                150.0,
                251.0,
                10.3,
                170.0,
            ),
            fragmento("Menos de 3.500 grados", 98.0, 254.0, 5.5, 57.0),
        ];
        let lineas = agrupar_lineas(&frags, 792.0);
        assert_eq!(lineas.len(), 2);
        assert!(lineas
            .iter()
            .all(|l| l.fragmentos.iter().all(|f| f.desplazamiento == 0.0)));
    }

    #[test]
    fn agrupar_lineas_separa_distinta_base() {
        let frags = vec![
            fragmento("Hola", 10.0, 100.0, 12.0, 30.0),
            fragmento("mundo", 10.0, 120.0, 12.0, 30.0),
        ];
        let lineas = agrupar_lineas(&frags, 792.0);
        assert_eq!(lineas.len(), 2);
    }

    #[test]
    fn texto_linea_sin_espacio_si_hueco_pequeno() {
        let linea = Linea {
            fragmentos: vec![
                fragmento("Evolu", 10.0, 100.0, 12.0, 30.0),
                fragmento("ción", 40.5, 100.0, 12.0, 25.0),
            ],
            x: 10.0,
            y: 100.0,
            tamano: 12.0,
            capitular: None,
        };
        assert_eq!(texto_linea(&linea, &Config::default()), "Evolución");
    }

    #[test]
    fn hueco_entre_mide_bien() {
        let prev = fragmento("Hola", 10.0, 100.0, 12.0, 30.0);
        let frag = fragmento("mundo", 45.0, 100.0, 12.0, 30.0);
        assert!((hueco_entre(&prev, &frag) - 5.0).abs() < 0.001);
    }

    #[test]
    fn racimos_agrupa_cercanos() {
        let out = racimos(vec![10.0, 10.5, 20.0], 1.0);
        assert_eq!(out.len(), 2);
        assert!((out[0] - 10.25).abs() < 0.001);
        assert!((out[1] - 20.0).abs() < 0.001);
    }

    #[test]
    fn segmentos_de_linea_parte_por_hueco() {
        let linea = Linea {
            fragmentos: vec![
                fragmento("A", 10.0, 100.0, 12.0, 20.0),
                fragmento("B", 100.0, 100.0, 12.0, 20.0),
            ],
            x: 10.0,
            y: 100.0,
            tamano: 12.0,
            capitular: None,
        };
        let segs = segmentos_de_linea(&linea, Config::default().hueco_segmento_min_pt);
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[1].0, 100.0);
    }

    #[test]
    fn color_resaltado_amarillo_y_azul() {
        assert_eq!(color_resaltado((255, 255, 0)), "yellow");
        assert_eq!(color_resaltado((0, 0, 255)), "blue");
        assert_eq!(color_resaltado((250, 250, 10)), "yellow");
    }

    #[test]
    fn colapsar_espacios_quita_dobles() {
        assert_eq!(colapsar_espacios("a  b   c"), "a b c");
        assert_eq!(colapsar_espacios("sin dobles"), "sin dobles");
    }

    #[test]
    fn segmentos_url_detecta_enlace() {
        let segs = segmentos_url("visita https://ejemplo.com hoy", None);
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[1].0, "https://ejemplo.com");
        assert_eq!(segs[1].1.as_deref(), Some("https://ejemplo.com"));
    }

    fn linea_de(frags: Vec<Fragmento>) -> Linea {
        let tam = frags.iter().map(|f| f.tamano).fold(0.0f32, f32::max);
        let x = frags.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
        Linea {
            x,
            y: 100.0,
            tamano: tam,
            fragmentos: frags,
            capitular: None,
        }
    }

    #[test]
    fn partir_titulo_dos_tamanos_en_dos_lineas() {
        // Título grande + subtítulo pequeño en la misma base.
        let linea = linea_de(vec![
            fragmento("TÍTULO", 80.0, 100.0, 24.0, 90.0),
            fragmento("subtítulo", 180.0, 100.0, 12.0, 60.0),
        ]);
        let out = partir_lineas_tamano_mixto(&[linea], &Config::default());
        assert_eq!(out.len(), 2);
        assert_eq!(texto_linea(&out[0], &Config::default()), "TÍTULO");
        assert_eq!(texto_linea(&out[1], &Config::default()), "subtítulo");
        assert!((out[0].tamano - 24.0).abs() < 0.001);
        assert!((out[1].tamano - 12.0).abs() < 0.001);
    }

    #[test]
    fn partir_titulo_viceversa_pequeno_grande() {
        let linea = linea_de(vec![
            fragmento("sub", 80.0, 100.0, 12.0, 30.0),
            fragmento("GRANDE", 120.0, 100.0, 24.0, 80.0),
        ]);
        let out = partir_lineas_tamano_mixto(&[linea], &Config::default());
        assert_eq!(out.len(), 2);
        assert_eq!(texto_linea(&out[0], &Config::default()), "sub");
        assert_eq!(texto_linea(&out[1], &Config::default()), "GRANDE");
    }

    #[test]
    fn partir_viñeta_basura_y_planeta_queda_un_item() {
        // Caso Planetas (Mercurio): viñeta 17 pt + glifo sin
        // decodificar (U+FFFD) + nombre 11,3 pt en la misma base.
        // La basura se descarta y la viñeta se reintegra al nombre:
        // queda UNA línea "◆ Mercurio" a 17 pt (tamaño mayor), que
        // la agrupación detecta como ítem de lista y separa del
        // título del documento, como sus hermanos.
        let linea = linea_de(vec![
            fragmento("\u{f0b7}", 80.1, 103.1, 17.0, 7.8),
            fragmento("\u{fffd}", 88.1, 103.1, 17.0, 16.9),
            fragmento("Mercurio", 96.5, 103.1, 11.3, 43.9),
        ]);
        let out = partir_lineas_tamano_mixto(&[linea], &Config::default());
        assert_eq!(out.len(), 1);
        assert_eq!(texto_linea(&out[0], &Config::default()), "\u{f0b7} Mercurio");
        assert!((out[0].tamano - 17.0).abs() < 0.001);
        assert!(!out[0]
            .fragmentos
            .iter()
            .any(|f| f.texto.contains('\u{fffd}')));
    }

    #[test]
    fn partir_descarta_racha_simbolos_tras_titulo() {
        let linea = linea_de(vec![
            fragmento("Título", 80.0, 100.0, 18.0, 50.0),
            fragmento("◆", 140.0, 100.0, 12.0, 12.0),
        ]);
        let out = partir_lineas_tamano_mixto(&[linea], &Config::default());
        assert_eq!(out.len(), 1);
        assert_eq!(texto_linea(&out[0], &Config::default()), "Título");
    }

    #[test]
    fn partir_no_toca_cuerpo_mixto() {
        // Cuerpo (< 13 pt) con dos tamaños: no es título, no se parte.
        let linea = linea_de(vec![
            fragmento("texto", 80.0, 100.0, 11.3, 40.0),
            fragmento("nota", 130.0, 100.0, 8.0, 25.0),
        ]);
        let out = partir_lineas_tamano_mixto(&[linea], &Config::default());
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].fragmentos.len(), 2);
    }

    #[test]
    fn partir_encabezado_numerado_bajo_umbral() {
        // (v0.62, R24) «4. OmniDocBench Evaluation Methodology»
        // 12 pt negrita + «Reading Order Extraction.» 10 pt en la
        // misma línea: el salto es 2,0 pt, exactamente la
        // tolerancia, así que ni la puerta de título ni las rachas
        // lo parten. La puerta O sí: 2 líneas, la primera
        // encabezado a 12 pt y la segunda cuerpo a 10 pt.
        let mut f1 = fragmento("4.", 80.0, 100.0, 12.0, 15.0);
        f1.negrita = true;
        let mut f2 = fragmento("OmniDocBench", 100.0, 100.0, 12.0, 80.0);
        f2.negrita = true;
        let mut f3 = fragmento("Evaluation", 185.0, 100.0, 12.0, 60.0);
        f3.negrita = true;
        let mut f4 = fragmento("Methodology", 250.0, 100.0, 12.0, 70.0);
        f4.negrita = true;
        let linea = linea_de(vec![
            f1,
            f2,
            f3,
            f4,
            fragmento("Reading", 335.0, 100.0, 10.0, 50.0),
            fragmento("Order", 390.0, 100.0, 10.0, 35.0),
            fragmento("Extraction.", 430.0, 100.0, 10.0, 65.0),
        ]);
        let out = partir_lineas_tamano_mixto(&[linea], &Config::default());
        assert_eq!(out.len(), 2);
        assert_eq!(
            texto_linea(&out[0], &Config::default()),
            "4. OmniDocBench Evaluation Methodology"
        );
        assert!((out[0].tamano - 12.0).abs() < 0.001);
        assert_eq!(
            texto_linea(&out[1], &Config::default()),
            "Reading Order Extraction."
        );
        assert!((out[1].tamano - 10.0).abs() < 0.001);
    }

    #[test]
    fn partir_no_parte_marcador_solo() {
        // (v0.62, R24) Guarda: el marcador solo («1.») no parte:
        // sería un ítem de lista, no un encabezado.
        let mut f1 = fragmento("1.", 80.0, 100.0, 12.0, 15.0);
        f1.negrita = true;
        let linea = linea_de(vec![
            f1,
            fragmento("Cuerpo del párrafo.", 100.0, 100.0, 10.0, 120.0),
        ]);
        let out = partir_lineas_tamano_mixto(&[linea], &Config::default());
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn partir_no_parte_encabezado_sin_negrita() {
        // (v0.62, R24) Guarda: sin negrita completa no es
        // encabezado: no se parte.
        let linea = linea_de(vec![
            fragmento("4.", 80.0, 100.0, 12.0, 15.0),
            fragmento("OmniDocBench", 100.0, 100.0, 12.0, 80.0),
            fragmento("Reading", 200.0, 100.0, 10.0, 50.0),
        ]);
        let out = partir_lineas_tamano_mixto(&[linea], &Config::default());
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn partir_no_toca_superindice() {
        // Superíndice pequeño sobre un título: el tamaño desplazado
        // no cuenta para el salto, así que no se parte.
        let mut sup = fragmento("2", 130.0, 100.0, 11.0, 8.0);
        sup.desplazamiento = -3.0;
        let linea = linea_de(vec![
            fragmento("E=mc", 80.0, 100.0, 16.0, 50.0),
            sup,
        ]);
        let out = partir_lineas_tamano_mixto(&[linea], &Config::default());
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].fragmentos.len(), 2);
    }

    #[test]
    fn partir_no_toca_capitular() {
        // Letra capitular grande + cuerpo: es un párrafo, no dos.
        let mut linea = linea_de(vec![
            fragmento("E", 80.0, 100.0, 28.0, 16.0),
            fragmento("ste es el cuerpo", 100.0, 100.0, 11.0, 110.0),
        ]);
        linea.capitular = Some(3);
        let out = partir_lineas_tamano_mixto(&[linea], &Config::default());
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].capitular, Some(3));
    }

    #[test]
    fn partir_no_toca_tamano_uniforme() {
        let linea = linea_de(vec![
            fragmento("Título", 80.0, 100.0, 17.0, 50.0),
            fragmento("único", 140.0, 100.0, 17.0, 40.0),
        ]);
        let out = partir_lineas_tamano_mixto(&[linea], &Config::default());
        assert_eq!(out.len(), 1);
        assert_eq!(texto_linea(&out[0], &Config::default()), "Título único");
    }

    #[test]
    fn partir_no_parte_palabra_con_inicial_grande() {
        // Regresión (corpus KillerPDF: "SOLITUDE" en
        // TextAlongLeftBorder/TextMargins1Value): la S inicial es
        // más grande (21,2 pt) que el resto (16,9 pt), pero van
        // pegadas (hueco 0): es UNA palabra, no dos títulos.
        let linea = linea_de(vec![
            fragmento("S", 80.6, 118.6, 21.2, 14.1),
            fragmento("OLITUDE", 94.7, 118.6, 16.9, 73.9),
        ]);
        let out = partir_lineas_tamano_mixto(&[linea], &Config::default());
        assert_eq!(out.len(), 1);
        assert_eq!(texto_linea(&out[0], &Config::default()), "SOLITUDE");
        assert!((out[0].tamano - 21.2).abs() < 0.001);
    }

    #[test]
    fn partir_no_parte_cambio_sin_hueco() {
        // Cambio de tamaño sin hueco de palabra: misma palabra.
        let linea = linea_de(vec![
            fragmento("AB", 80.0, 100.0, 20.0, 30.0),
            fragmento("cd", 110.0, 100.0, 14.0, 20.0),
        ]);
        let out = partir_lineas_tamano_mixto(&[linea], &Config::default());
        assert_eq!(out.len(), 1);
        assert_eq!(texto_linea(&out[0], &Config::default()), "ABcd");
    }

    #[test]
    fn partir_no_parte_campo_formulario() {
        // Regresión (corpus py-pdf: text-field-appearances): la
        // etiqueta (9 pt) y el valor del campo (14 pt, w:sdt) van
        // juntos; partirlos dejaba el valor solo en su párrafo.
        let mut valor = fragmento("Jane", 200.0, 100.0, 14.0, 30.0);
        valor.campo_formulario = Some("form_da".to_string());
        let linea = linea_de(vec![
            fragmento("form_da: no /DA", 80.0, 100.0, 9.0, 90.0),
            valor,
        ]);
        let out = partir_lineas_tamano_mixto(&[linea], &Config::default());
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].fragmentos.len(), 2);
    }
    #[test]
    fn r138_saltillo_entrelazado_en_su_sitio() {
        // (v0.90, R138) Glifo de respaldo dentro del span de la
        // línea principal: antes caía al final («abcd efgh ijklʼ»),
        // ahora parte la principal por su posición de glifo. Con
        // hueco de palabra tras el glifo, el espacio marcador se
        // conserva detrás; llenando el hueco, se quita.
        let mut principal = fragmento("abcd efgh ijkl", 0.0, 100.0, 12.0, 84.0);
        principal.glifos_x = (0..14).map(|i| i as f32 * 6.0).collect();
        let frags = vec![principal, fragmento("ʼ", 24.0, 100.0, 12.0, 2.3)];
        let lineas = agrupar_lineas(&frags, 792.0);
        assert_eq!(lineas.len(), 1);
        assert_eq!(texto_linea(&lineas[0], &Config::default()), "abcdʼ efgh ijkl");
        // Dentro de palabra: el glifo llena el hueco marcador.
        let mut principal = fragmento("abcd efgh", 0.0, 100.0, 12.0, 54.0);
        principal.glifos_x = (0..9).map(|i| i as f32 * 6.0).collect();
        let frags = vec![principal, fragmento("ʼ", 24.0, 100.0, 12.0, 5.5)];
        let lineas = agrupar_lineas(&frags, 792.0);
        assert_eq!(texto_linea(&lineas[0], &Config::default()), "abcdʼefgh");
    }

    #[test]
    fn r138_sin_posiciones_estima_por_anchos() {
        // Sin glifos_x (fragmento no venido del intérprete) las
        // posiciones se estiman por anchos típicos escalados.
        let frags = vec![
            fragmento("Guirá laatu didxazá", 72.0, 100.0, 12.0, 102.7),
            fragmento("ʼ", 72.0 + 28.7, 100.0, 12.0, 2.3),
        ];
        let lineas = agrupar_lineas(&frags, 792.0);
        let texto = texto_linea(&lineas[0], &Config::default());
        assert!(texto.starts_with("Guiráʼ"), "{texto}");
    }

    #[test]
    fn r138_no_entrelaza_desplazado_ni_otra_base() {
        // Un superíndice contenido no parte la línea: su
        // desplazamiento difiere y se queda donde el orden por x
        // lo dejaba (tras la principal).
        let mut sup = fragmento("2", 24.0, 100.0, 8.0, 4.0);
        sup.desplazamiento = -3.0;
        let frags = vec![fragmento("abcd efgh ijkl", 0.0, 100.0, 12.0, 84.0), sup];
        let lineas = agrupar_lineas(&frags, 792.0);
        assert_eq!(lineas[0].fragmentos.len(), 2);
        assert_eq!(lineas[0].fragmentos[0].texto, "abcd efgh ijkl");
    }

    #[test]
    fn r139_arabe_un_fragmento_a_orden_logico() {
        // Frase en un Tj visual, con número (123 no se invierte),
        // mixto con latino y formas de presentación.
        assert_eq!(bidi_intra_fragmento("مكيلع مالسلا"), "السلام عليكم");
        assert_eq!(bidi_intra_fragmento("لاير 123 رعسلا"), "السعر 123 ريال");
        assert_eq!(
            bidi_intra_fragmento("Hola مكيلع مالسلا mundo"),
            "Hola السلام عليكم mundo"
        );
        assert_eq!(
            bidi_intra_fragmento("\u{fee1}\u{fe8e}\u{fee0}\u{feb3}"),
            "سلام"
        );
        assert_eq!(bidi_intra_fragmento("םלוע םולש"), "שלום עולם");
    }

    #[test]
    fn r139_no_toca_palabra_suelta_ni_latino() {
        // Palabra RTL suelta sin presentación: indistinguible de la
        // lógica posicionada en RTL (dos fragmentos, v0.17); no se
        // toca. El latino tampoco.
        assert_eq!(bidi_intra_fragmento("عليكم"), "عليكم");
        assert_eq!(bidi_intra_fragmento("حبيبي habibi"), "حبيبي habibi");
        assert_eq!(
            bidi_intra_fragmento("Texto latino normal."),
            "Texto latino normal."
        );
    }

    #[test]
    fn r139_dos_fragmentos_arabes_siguen_bien() {
        // El caso que ya salía correcto desde v0.17: palabras
        // lógicas posicionadas RTL, reordenadas entre fragmentos.
        let frags = vec![
            fragmento("السلام", 200.0, 100.0, 14.0, 50.0),
            fragmento("عليكم", 140.0, 100.0, 14.0, 42.0),
        ];
        let lineas = agrupar_lineas(&frags, 792.0);
        assert_eq!(texto_linea(&lineas[0], &Config::default()), "السلام عليكم");
    }

    #[test]
    fn r139_corrida_rtl_no_se_fusiona_con_latina() {
        // La corrida árabe pura va aparte para llevar w:rtl.
        let linea = linea_de(vec![
            fragmento("Hola", 10.0, 100.0, 12.0, 25.0),
            fragmento("السلام عليكم", 40.0, 100.0, 12.0, 60.0),
        ]);
        let corridas = linea.corridas(&Config::default());
        assert_eq!(corridas.len(), 2, "{corridas:?}");
        assert!(corridas[1].texto.contains("السلام"));
    }

}
