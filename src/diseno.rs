//! Diseño: corta los párrafos en renglones según el ancho útil y
//! los reparte en páginas. También coloca las tablas (con repetición
//! de la fila de encabezado), las imágenes y los encabezados y pies.
//! Es el corazón del motor.

use crate::fuentes::{pt_a_mm, Fuentes};
use crate::modelo::{
    Alineacion, Bloque, BordesTabla, Documento, Parrafo, Tabla, TipoForma,
};
use std::collections::HashMap;
use std::collections::HashSet;

/// Regla y hueco sobre las notas al pie, en mm.
const SEPARADOR_NOTAS_MM: f32 = 3.0;
/// Ancho reservado a la izquierda para el número de la nota, en mm.
const NUMERO_NOTA_MM: f32 = 5.0;

/// Estado de las notas al pie de la página en curso: qué notas van
/// en ella y cuánto espacio reservan al pie.
struct NotasPagina<'a> {
    /// Mapa número -> párrafos de la nota.
    mapa: &'a HashMap<u32, Vec<Parrafo>>,
    /// Notas reservadas en la página en curso, en orden de
    /// referencia: (número, renglones con y relativa a 0, altura).
    unidades: Vec<(u32, Vec<Linea>, f32)>,
    /// Números cuya referencia ya cayó en esta página (la nota
    /// pertenece a esta página); el resto son provisionales y se
    /// mueven con su referencia si el párrafo salta de página.
    confirmadas: Vec<u32>,
    /// Altura reservada al pie (regla + hueco + renglones), en mm.
    reserva_mm: f32,
}

impl<'a> NotasPagina<'a> {
    fn nuevo(mapa: &'a HashMap<u32, Vec<Parrafo>>) -> Self {
        NotasPagina {
            mapa,
            unidades: Vec::new(),
            confirmadas: Vec::new(),
            reserva_mm: 0.0,
        }
    }

    /// Límite inferior del cuerpo en esta página (el pie de página
    /// de Word no cuenta: las notas ocupan su sitio al fondo).
    fn limite(&self, pagina: &crate::modelo::Pagina) -> f32 {
        pagina.alto_mm - pagina.margen_inferior_mm - self.reserva_mm
    }

    /// Recalcula la reserva a partir de las unidades en curso.
    fn recalcular_reserva(&mut self) {
        self.reserva_mm = if self.unidades.is_empty() {
            0.0
        } else {
            SEPARADOR_NOTAS_MM + self.unidades.iter().map(|u| u.2).sum::<f32>()
        };
    }

    /// Reserva espacio para las notas referenciadas (las que aún no
    /// están en esta página), diseñando sus renglones. Quedan
    /// provisionales hasta que su referencia caiga en la página.
    fn reservar(
        &mut self,
        ids: &[u32],
        fuentes: &Fuentes,
        x_mm: f32,
        ancho_util_mm: f32,
    ) {
        for &id in ids {
            if self.unidades.iter().any(|u| u.0 == id) {
                continue;
            }
            let Some(parrafos) = self.mapa.get(&id) else {
                continue;
            };
            // Los renglones se diseñan con y relativa a 0; al
            // colocarlos al pie se apilan en orden de referencia.
            let (mut lineas, y_final) = diseniar_parrafos(
                parrafos,
                fuentes,
                x_mm + NUMERO_NOTA_MM,
                0.0,
                ancho_util_mm - NUMERO_NOTA_MM,
            );
            if let Some(primera) = lineas.first_mut() {
                let ancho_num = pt_a_mm(fuentes.ancho_texto_pt(
                    "",
                    &id.to_string(),
                    false,
                    false,
                    8.0,
                ));
                primera.palabras.insert(
                    0,
                    Palabra {
                        texto: id.to_string(),
                        negrita: false,
                        cursiva: false,
                        fuente: String::new(),
                        subrayado: false,
                        tamano_pt: 8.0,
                        color: None,
                        nota_pie: None,
                        x_mm,
                        ancho_mm: ancho_num,
                        espacio_antes: false,
                    },
                );
            }
            self.unidades.push((id, lineas, y_final));
        }
        self.recalcular_reserva();
    }

    /// Marca las notas cuyas referencias ya cayeron en la página en
    /// curso: su texto pertenece a esta página.
    fn confirmar(&mut self, ids: &[u32]) {
        for &id in ids {
            if self.unidades.iter().any(|u| u.0 == id)
                && !self.confirmadas.contains(&id)
            {
                self.confirmadas.push(id);
            }
        }
    }

    /// Coloca al pie de la última página las notas que le
    /// pertenecen y limpia el estado para la página siguiente. Las
    /// provisionales (referencia aún sin colocar) se quedan
    /// reservadas y se mueven a la página siguiente con su
    /// referencia. Al final del documento (`todas=true`) se
    /// colocan también las que queden, por si su referencia vive
    /// en un cuadro de texto o en otra nota.
    fn finalizar(
        &mut self,
        paginas: &mut Vec<PaginaDisenada>,
        pagina: &crate::modelo::Pagina,
        todas: bool,
    ) {
        if self.unidades.is_empty() {
            self.reserva_mm = 0.0;
            return;
        }
        let limite_inf = pagina.alto_mm - pagina.margen_inferior_mm;
        let arriba = limite_inf - self.reserva_mm;
        // Apila las unidades que se colocan, en orden de referencia.
        let mut y_nota = arriba + SEPARADOR_NOTAS_MM;
        let mut lineas: Vec<Linea> = Vec::new();
        let mut resto: Vec<(u32, Vec<Linea>, f32)> = Vec::new();
        for (id, mut ls, alto) in std::mem::take(&mut self.unidades) {
            if todas || self.confirmadas.contains(&id) {
                for l in ls.iter_mut() {
                    l.y_mm += y_nota;
                }
                y_nota += alto;
                lineas.append(&mut ls);
            } else {
                resto.push((id, ls, alto));
            }
        }
        self.unidades = resto;
        self.confirmadas.clear();
        self.recalcular_reserva();
        if lineas.is_empty() {
            return;
        }
        let ultima = paginas.last_mut().unwrap();
        ultima.notas_pie = lineas;
        ultima.separador_notas_y_mm = Some(arriba);
    }

    /// Termina la página actual (con sus notas confirmadas) y abre
    /// una nueva; las provisionales se mueven a la nueva página.
    fn nueva_pagina(
        &mut self,
        paginas: &mut Vec<PaginaDisenada>,
        pagina: &crate::modelo::Pagina,
    ) {
        self.finalizar(paginas, pagina, false);
        paginas.push(nueva_pagina(pagina));
    }
}

/// Una palabra ya medida y colocada en un renglón.
#[derive(Debug, Clone)]
pub struct Palabra {
    pub texto: String,
    pub negrita: bool,
    pub cursiva: bool,
    /// Familia canónica (resuelta por el registro de fuentes).
    pub fuente: String,
    /// Subrayado (w:u): se dibuja una línea bajo la palabra.
    pub subrayado: bool,
    pub tamano_pt: f32,
    /// Color en hexadecimal RRGGBB, si lo tiene.
    pub color: Option<String>,
    /// Número de nota al pie que referencia esta palabra, si es
    /// una referencia (el número en superíndice del cuerpo).
    pub nota_pie: Option<u32>,
    /// Posición horizontal dentro de la página, en mm.
    pub x_mm: f32,
    pub ancho_mm: f32,
    /// Si antes de esta palabra había un espacio en el texto
    /// original. Falso cuando va pegada a la anterior (p. ej. una
    /// coma que empieza la corrida siguiente): así no se inventa
    /// un hueco donde Word no lo pone.
    pub espacio_antes: bool,
}

/// Un renglón ya colocado en una página.
#[derive(Debug, Clone)]
pub struct Linea {
    pub palabras: Vec<Palabra>,
    /// Distancia desde el borde superior de la página, en mm.
    pub y_mm: f32,
    /// Alto del renglón, en mm.
    pub alto_mm: f32,
}

/// Una celda de tabla ya diseñada.
#[derive(Debug, Clone)]
pub struct CeldaDisenada {
    /// Renglones de la celda, con y relativa a la parte superior
    /// de la fila (sin el margen superior de celda).
    pub lineas: Vec<Linea>,
    pub x_mm: f32,
    pub ancho_mm: f32,
    pub sombreado: Option<String>,
    pub grid_span: u32,
    pub bordes: BordesTabla,
}

/// Una fila de tabla ya diseñada.
#[derive(Debug, Clone)]
pub struct FilaDisenada {
    pub celdas: Vec<CeldaDisenada>,
    /// Distancia desde el borde superior de la página, en mm.
    pub y_mm: f32,
    /// Alto de la fila, en mm.
    pub alto_mm: f32,
    pub es_encabezado: bool,
}

/// Una tabla ya diseñada (un fragmento: si la tabla se parte entre
/// páginas, cada página tiene su propio fragmento).
#[derive(Debug, Clone)]
pub struct TablaDisenada {
    pub filas: Vec<FilaDisenada>,
    pub x_mm: f32,
    pub ancho_mm: f32,
    pub bordes: BordesTabla,
    /// ¿Es el primer fragmento de la tabla? (lleva el borde superior)
    pub es_primer_fragmento: bool,
    /// ¿Es el último fragmento de la tabla? (lleva el borde inferior)
    pub es_ultimo_fragmento: bool,
}

/// Una imagen ya colocada en una página.
#[derive(Debug, Clone)]
pub struct ImagenDisenada {
    pub datos: Vec<u8>,
    pub x_mm: f32,
    /// Distancia desde el borde superior de la página, en mm.
    pub y_mm: f32,
    pub ancho_mm: f32,
    pub alto_mm: f32,
}

/// Una forma ya colocada en una página.
#[derive(Debug, Clone)]
pub struct FormaDisenada {
    pub tipo: crate::modelo::TipoForma,
    pub x_mm: f32,
    /// Distancia desde el borde superior de la página, en mm.
    pub y_mm: f32,
    pub ancho_mm: f32,
    pub alto_mm: f32,
    /// Color de relleno en hexadecimal RRGGBB; None = sin relleno.
    pub relleno: Option<String>,
    /// Color del borde en hexadecimal RRGGBB; None = negro.
    pub borde_color: Option<String>,
    /// Grosor del borde en puntos; 0 = sin borde.
    pub borde_ancho_pt: f32,
    pub volteo_h: bool,
    pub volteo_v: bool,
    /// Renglones dentro de la forma (solo el cuadro de texto).
    pub lineas: Vec<Linea>,
}

/// Una página con sus renglones.
#[derive(Debug, Clone)]
pub struct PaginaDisenada {
    pub lineas: Vec<Linea>,
    pub tablas: Vec<TablaDisenada>,
    pub imagenes: Vec<ImagenDisenada>,
    pub formas: Vec<FormaDisenada>,
    /// Renglones del encabezado.
    pub encabezado: Vec<Linea>,
    /// Renglones del pie.
    pub pie: Vec<Linea>,
    /// Renglones de las notas al pie de esta página.
    pub notas_pie: Vec<Linea>,
    /// Posición (desde arriba, en mm) de la regla que separa las
    /// notas al pie del cuerpo; None si no hay notas.
    pub separador_notas_y_mm: Option<f32>,
    pub ancho_mm: f32,
    pub alto_mm: f32,
}

fn nueva_pagina(pagina: &crate::modelo::Pagina) -> PaginaDisenada {
    PaginaDisenada {
        lineas: Vec::new(),
        tablas: Vec::new(),
        imagenes: Vec::new(),
        formas: Vec::new(),
        encabezado: Vec::new(),
        pie: Vec::new(),
        notas_pie: Vec::new(),
        separador_notas_y_mm: None,
        ancho_mm: pagina.ancho_mm,
        alto_mm: pagina.alto_mm,
    }
}

/// Recorre todos los párrafos del documento y anota como aviso cada
/// familia pedida que el registro no conoce (se usará la de defecto).
fn avisar_fuentes_desconocidas(doc: &mut Documento, fuentes: &Fuentes) {
    fn en_parrafos(parrafos: &[Parrafo], fuentes: &Fuentes, vistas: &mut HashSet<String>, avisos: &mut Vec<String>) {
        for p in parrafos {
            for c in &p.corridas {
                let nombre = c.fuente.trim();
                if !nombre.is_empty()
                    && !fuentes.es_conocida(nombre)
                    && vistas.insert(nombre.to_string())
                {
                    avisos.push(format!(
                        "fuente '{}' no instalada, se usa {} en su lugar",
                        nombre,
                        fuentes.nombre_defecto()
                    ));
                }
            }
        }
    }
    fn en_bloques(bloques: &[Bloque], fuentes: &Fuentes, vistas: &mut HashSet<String>, avisos: &mut Vec<String>) {
        for b in bloques {
            match b {
                Bloque::Parrafo(p) => en_parrafos(std::slice::from_ref(p), fuentes, vistas, avisos),
                Bloque::Tabla(t) => {
                    for fila in &t.filas {
                        for celda in &fila.celdas {
                            en_parrafos(&celda.parrafos, fuentes, vistas, avisos);
                        }
                    }
                }
                Bloque::Forma(f) => en_parrafos(&f.parrafos, fuentes, vistas, avisos),
                Bloque::Imagen(_) => {}
            }
        }
    }
    let mut vistas: HashSet<String> = HashSet::new();
    let mut nuevos: Vec<String> = Vec::new();
    en_bloques(&doc.bloques, fuentes, &mut vistas, &mut nuevos);
    en_parrafos(&doc.encabezado, fuentes, &mut vistas, &mut nuevos);
    en_parrafos(&doc.pie, fuentes, &mut vistas, &mut nuevos);
    for paras in doc.notas_pie.values() {
        en_parrafos(paras, fuentes, &mut vistas, &mut nuevos);
    }
    for a in nuevos {
        if !doc.avisos.contains(&a) {
            doc.avisos.push(a);
        }
    }
}

/// ¿La página no tiene todavía ningún contenido?
fn pagina_vacia(p: &PaginaDisenada) -> bool {
    p.lineas.is_empty()
        && p.tablas.is_empty()
        && p.imagenes.is_empty()
        && p.formas.is_empty()
}

/// Convierte un Documento en páginas listas para escribir en PDF.
pub fn diseniar(doc: &mut Documento, fuentes: &Fuentes) -> Vec<PaginaDisenada> {
    // Fuentes pedidas que no están instaladas: un aviso por nombre,
    // y el registro usa la familia por defecto en su lugar.
    avisar_fuentes_desconocidas(doc, fuentes);

    let pagina = doc.pagina;
    let ancho_util = pagina.ancho_util_mm();
    let mut paginas: Vec<PaginaDisenada> = vec![nueva_pagina(&pagina)];
    let mut y = pagina.margen_superior_mm;
    let mut notas = NotasPagina::nuevo(&doc.notas_pie);

    for bloque in &doc.bloques {
        match bloque {
            Bloque::Parrafo(parrafo) => {
                // Notas al pie que referencia este párrafo: se
                // reservan en esta página antes de poner el texto,
                // para que el cuerpo no se solape con ellas.
                let mut ids: Vec<u32> = Vec::new();
                for c in &parrafo.corridas {
                    if let Some(n) = c.nota_pie {
                        if !ids.contains(&n) {
                            ids.push(n);
                        }
                    }
                }
                if !ids.is_empty() {
                    notas.reservar(
                        &ids,
                        fuentes,
                        pagina.margen_izquierdo_mm,
                        ancho_util,
                    );
                }

                // Espacio antes del párrafo.
                y += pt_a_mm(parrafo.espacio_antes_pt);

                // La sangría izquierda estrecha el ancho útil y desplaza
                // el texto a la derecha (listas y párrafos con sangría).
                let ancho_texto = ancho_util - parrafo.sangria_izq_mm;
                let x_texto = pagina.margen_izquierdo_mm + parrafo.sangria_izq_mm;
                let primera = parrafo.sangria_primera_linea_mm;
                let renglones =
                    cortar_parrafo(parrafo, fuentes, ancho_texto, primera);
                let interlineado = if parrafo.interlineado > 0.0 {
                    parrafo.interlineado
                } else {
                    1.15
                };

                for (i, renglon) in renglones.iter().enumerate() {
                    let alto_linea = pt_a_mm(
                        fuentes.altura_linea_pt(&renglon.familia_max, renglon.tamano_max_pt)
                            * interlineado,
                    );
                    // Si el renglón no cabe, nueva página.
                    if y + alto_linea > notas.limite(&pagina)
                        && !pagina_vacia(paginas.last().unwrap())
                    {
                        notas.nueva_pagina(&mut paginas, &pagina);
                        y = pagina.margen_superior_mm;
                    }

                    let ultimo = i + 1 == renglones.len();
                    // La primera línea empieza más a la derecha y
                    // dispone de menos ancho por su sangría.
                    let (x_renglon, ancho_renglon) = if i == 0 && primera > 0.0 {
                        (x_texto + primera, (ancho_texto - primera).max(5.0))
                    } else {
                        (x_texto, ancho_texto)
                    };
                    let mut linea = colocar_renglon(
                        renglon,
                        fuentes,
                        parrafo.alineacion,
                        ultimo,
                        x_renglon,
                        ancho_renglon,
                        y,
                        alto_linea,
                    );
                    // La etiqueta de lista va en la zona colgante, en el
                    // primer renglón del párrafo, sin afectar el ancho.
                    if i == 0 {
                        insertar_marcador(
                            &mut linea,
                            parrafo,
                            fuentes,
                            x_texto,
                            pagina.margen_izquierdo_mm,
                        );
                    }
                    // Si este renglón trae la referencia de una nota,
                    // la nota pertenece a esta página.
                    let mut refs: Vec<u32> = Vec::new();
                    for p in linea.palabras.iter() {
                        if let Some(n) = p.nota_pie {
                            if !refs.contains(&n) {
                                refs.push(n);
                            }
                        }
                    }
                    paginas.last_mut().unwrap().lineas.push(linea);
                    y += alto_linea;
                    if !refs.is_empty() {
                        notas.confirmar(&refs);
                    }
                }

                // Espacio después del párrafo.
                y += pt_a_mm(parrafo.espacio_despues_pt);
            }
            Bloque::Tabla(tabla) => {
                diseniar_tabla(
                    tabla,
                    fuentes,
                    &pagina,
                    &mut paginas,
                    &mut y,
                    &mut doc.avisos,
                    &mut notas,
                );
            }
            Bloque::Imagen(imagen) => {
                let mut ancho = imagen.ancho_mm;
                let mut alto = imagen.alto_mm;
                if ancho > ancho_util {
                    let factor = ancho_util / ancho;
                    ancho *= factor;
                    alto *= factor;
                }
                if y + alto > notas.limite(&pagina)
                    && !pagina_vacia(paginas.last().unwrap())
                {
                    notas.nueva_pagina(&mut paginas, &pagina);
                    y = pagina.margen_superior_mm;
                }
                paginas.last_mut().unwrap().imagenes.push(ImagenDisenada {
                    datos: imagen.datos.clone(),
                    x_mm: pagina.margen_izquierdo_mm,
                    y_mm: y,
                    ancho_mm: ancho,
                    alto_mm: alto,
                });
                y += alto;
            }
            Bloque::Forma(forma) => {
                diseniar_forma(forma, fuentes, &pagina, &mut paginas, &mut y, &mut notas);
            }
        }
    }

    // Notas al pie de la última página (también las que queden sin
    // confirmar, por si su referencia vive en un cuadro de texto).
    notas.finalizar(&mut paginas, &pagina, true);

    // Encabezados y pies: se dibujan en cada página con su número.
    let mut aviso_encabezado = false;
    let mut aviso_pie = false;
    let n_paginas = paginas.len();
    for i in 0..n_paginas {
        let numero = (i + 1) as u32;
        if !doc.encabezado.is_empty() {
            let paras = sustituir_numero_pagina(&doc.encabezado, numero);
            let (lineas, y_final) = diseniar_parrafos(
                &paras,
                fuentes,
                pagina.margen_izquierdo_mm,
                doc.dist_encabezado_mm,
                ancho_util,
            );
            if y_final > pagina.margen_superior_mm && !aviso_encabezado {
                aviso_encabezado = true;
                doc.avisos.push(
                    "el encabezado es más alto que el margen superior y se solapa con el texto"
                        .to_string(),
                );
            }
            paginas[i].encabezado = lineas;
        }
        if !doc.pie.is_empty() {
            let paras = sustituir_numero_pagina(&doc.pie, numero);
            let (mut lineas, altura) =
                diseniar_parrafos(&paras, fuentes, pagina.margen_izquierdo_mm, 0.0, ancho_util);
            let y_pie = pagina.alto_mm - doc.dist_pie_mm - altura;
            for l in lineas.iter_mut() {
                l.y_mm += y_pie;
            }
            if y_pie < pagina.alto_mm - pagina.margen_inferior_mm && !aviso_pie {
                aviso_pie = true;
                doc.avisos.push(
                    "el pie es más alto que el margen inferior y se solapa con el texto"
                        .to_string(),
                );
            }
            paginas[i].pie = lineas;
        }
    }

    paginas
}

/// Sustituye las corridas de número de página por el número real.
fn sustituir_numero_pagina(parrafos: &[Parrafo], numero: u32) -> Vec<Parrafo> {
    let mut copia = parrafos.to_vec();
    for p in copia.iter_mut() {
        for c in p.corridas.iter_mut() {
            if c.numero_pagina {
                c.texto = numero.to_string();
            }
        }
    }
    copia
}

/// Diseña unos párrafos sin partirlos entre páginas (para celdas,
/// encabezados y pies). Devuelve los renglones y la y final.
fn diseniar_parrafos(
    parrafos: &[Parrafo],
    fuentes: &Fuentes,
    x_mm: f32,
    y_inicial_mm: f32,
    ancho_mm: f32,
) -> (Vec<Linea>, f32) {
    let mut lineas = Vec::new();
    let mut y = y_inicial_mm;
    for parrafo in parrafos {
        y += pt_a_mm(parrafo.espacio_antes_pt);
        let ancho_texto = ancho_mm - parrafo.sangria_izq_mm;
        let x_texto = x_mm + parrafo.sangria_izq_mm;
        let primera = parrafo.sangria_primera_linea_mm;
        let renglones = cortar_parrafo(parrafo, fuentes, ancho_texto, primera);
        let interlineado = if parrafo.interlineado > 0.0 {
            parrafo.interlineado
        } else {
            1.15
        };
        for (i, renglon) in renglones.iter().enumerate() {
            let alto_linea =
                pt_a_mm(fuentes.altura_linea_pt(&renglon.familia_max, renglon.tamano_max_pt) * interlineado);
            let ultimo = i + 1 == renglones.len();
            // La primera línea empieza más a la derecha y dispone
            // de menos ancho por su sangría.
            let (x_renglon, ancho_renglon) = if i == 0 && primera > 0.0 {
                (x_texto + primera, (ancho_texto - primera).max(5.0))
            } else {
                (x_texto, ancho_texto)
            };
            let mut linea = colocar_renglon(
                renglon,
                fuentes,
                parrafo.alineacion,
                ultimo,
                x_renglon,
                ancho_renglon,
                y,
                alto_linea,
            );
            if i == 0 {
                insertar_marcador(&mut linea, parrafo, fuentes, x_texto, x_mm);
            }
            lineas.push(linea);
            y += alto_linea;
        }
        y += pt_a_mm(parrafo.espacio_despues_pt);
    }
    (lineas, y)
}

/// Inserta la etiqueta de lista en la zona colgante del primer
/// renglón de un párrafo, sin comerse el texto.
fn insertar_marcador(
    linea: &mut Linea,
    parrafo: &Parrafo,
    fuentes: &Fuentes,
    x_texto: f32,
    x_min_mm: f32,
) {
    if let Some(m) = &parrafo.marcador {
        let ancho_marcador =
            pt_a_mm(fuentes.ancho_texto_pt("", &m.texto, false, false, m.tamano_pt));
        let mut x_marcador = x_texto - parrafo.sangria_colgante_mm;
        // Que no se coma el texto: como mucho termina 1 mm antes
        // de donde empieza el texto.
        let fin_max = x_texto - 1.0;
        if x_marcador + ancho_marcador > fin_max {
            x_marcador = fin_max - ancho_marcador;
        }
        if x_marcador < x_min_mm {
            x_marcador = x_min_mm;
        }
        linea.palabras.insert(
            0,
            Palabra {
                texto: m.texto.clone(),
                negrita: false,
                cursiva: false,
                fuente: String::new(),
                subrayado: false,
                tamano_pt: m.tamano_pt,
                color: m.color.clone(),
                nota_pie: None,
                x_mm: x_marcador,
                ancho_mm: ancho_marcador,
                espacio_antes: false,
            },
        );
    }
}

/// Diseña una tabla: reparte sus filas entre páginas repitiendo la
/// fila de encabezado cuando la tabla continúa en otra página.
/// Actualiza `y` con la posición tras la última fila.
fn diseniar_tabla(
    tabla: &Tabla,
    fuentes: &Fuentes,
    pagina: &crate::modelo::Pagina,
    paginas: &mut Vec<PaginaDisenada>,
    y: &mut f32,
    avisos: &mut Vec<String>,
    notas: &mut NotasPagina,
) {
    let ancho_util = pagina.ancho_util_mm();
    let mut limite_inf = notas.limite(pagina);

    // Columnas: de w:tblGrid; si no hay, a partes iguales. Si la
    // suma se pasa del ancho útil, se escalan para que quepa.
    let n_cols = tabla
        .filas
        .iter()
        .map(|f| f.celdas.iter().map(|c| c.grid_span as usize).sum::<usize>())
        .max()
        .unwrap_or(0)
        .max(1);
    let mut anchos: Vec<f32> = if tabla.anchos_columna_mm.is_empty() {
        vec![ancho_util / n_cols as f32; n_cols]
    } else {
        tabla.anchos_columna_mm.clone()
    };
    let suma: f32 = anchos.iter().sum();
    if suma > ancho_util && suma > 0.0 {
        let factor = ancho_util / suma;
        for a in anchos.iter_mut() {
            *a *= factor;
        }
    }
    let mut x_col: Vec<f32> = Vec::with_capacity(anchos.len());
    let mut acc = pagina.margen_izquierdo_mm;
    for a in &anchos {
        x_col.push(acc);
        acc += *a;
    }
    let ancho_tabla: f32 = anchos.iter().sum();
    let m = tabla.margen_celda_mm;

    // Primero se diseñan todas las filas (renglones relativos a la
    // parte superior de la fila) y luego se emiten con paginación.
    struct FilaPrevia {
        celdas: Vec<CeldaDisenada>,
        alto_mm: f32,
        es_encabezado: bool,
    }
    let mut previas: Vec<FilaPrevia> = Vec::new();
    for fila in &tabla.filas {
        let mut celdas: Vec<CeldaDisenada> = Vec::new();
        let mut alto_fila: f32 = 0.0;
        let mut col = 0usize;
        for celda in &fila.celdas {
            if col >= anchos.len() {
                break;
            }
            let span = celda.grid_span.max(1) as usize;
            let fin = (col + span).min(anchos.len());
            let ancho_celda: f32 = anchos[col..fin].iter().sum();
            let x_celda = x_col[col];
            let ancho_texto = (ancho_celda - m[1] - m[3]).max(5.0);
            let (lineas, y_final) = diseniar_parrafos(
                &celda.parrafos,
                fuentes,
                x_celda + m[3],
                0.0,
                ancho_texto,
            );
            let alto_celda = y_final + m[2];
            alto_fila = alto_fila.max(alto_celda);
            celdas.push(CeldaDisenada {
                lineas,
                x_mm: x_celda,
                ancho_mm: ancho_celda,
                sombreado: celda.sombreado.clone(),
                grid_span: celda.grid_span,
                bordes: celda.bordes.clone(),
            });
            col = fin;
        }
        previas.push(FilaPrevia {
            celdas,
            alto_mm: alto_fila,
            es_encabezado: fila.es_encabezado,
        });
    }

    // Fila de encabezado ya diseñada, para repetirla.
    let encabezado: Option<(Vec<CeldaDisenada>, f32)> = previas
        .iter()
        .find(|f| f.es_encabezado)
        .map(|f| (f.celdas.clone(), f.alto_mm));

    // Índice del fragmento de esta tabla en la página actual.
    let mut frag_idx: Option<usize> = None;
    let mut ya_hay_fragmento = false;
    let alto_util_pagina = limite_inf - pagina.margen_superior_mm;
    for previa in &previas {
        // Si la fila no cabe y la página ya tiene contenido, a otra
        // página (repitiendo el encabezado si toca).
        if *y + previa.alto_mm > limite_inf && !pagina_vacia(paginas.last().unwrap()) {
            notas.nueva_pagina(paginas, pagina);
            *y = pagina.margen_superior_mm;
            limite_inf = notas.limite(pagina);
            frag_idx = None;
            if !previa.es_encabezado {
                if let Some((hdr_celdas, hdr_alto)) = &encabezado {
                    emitir_fila_tabla(
                        paginas,
                        &mut frag_idx,
                        hdr_celdas,
                        *hdr_alto,
                        true,
                        *y,
                        m[0],
                        pagina.margen_izquierdo_mm,
                        ancho_tabla,
                        &tabla.bordes,
                        !ya_hay_fragmento,
                    );
                    ya_hay_fragmento = true;
                    *y += *hdr_alto;
                }
            }
        }
        if previa.alto_mm > alto_util_pagina {
            avisos.push(
                "una fila de tabla es más alta que la página y se desborda".to_string(),
            );
        }
        emitir_fila_tabla(
            paginas,
            &mut frag_idx,
            &previa.celdas,
            previa.alto_mm,
            previa.es_encabezado,
            *y,
            m[0],
            pagina.margen_izquierdo_mm,
            ancho_tabla,
            &tabla.bordes,
            !ya_hay_fragmento,
        );
        ya_hay_fragmento = true;
        *y += previa.alto_mm;
    }
    // El último fragmento de la tabla lleva el borde inferior.
    if let Some(t) = paginas.last_mut().unwrap().tablas.last_mut() {
        t.es_ultimo_fragmento = true;
    }
}

/// Coloca una forma en el flujo del texto, en la página en curso.
fn diseniar_forma(
    forma: &crate::modelo::Forma,
    fuentes: &Fuentes,
    pagina: &crate::modelo::Pagina,
    paginas: &mut Vec<PaginaDisenada>,
    y: &mut f32,
    notas: &mut NotasPagina,
) {
    let ancho_util = pagina.ancho_util_mm();
    let mut ancho = forma.ancho_mm;
    let mut alto = forma.alto_mm;
    if ancho > ancho_util {
        let factor = ancho_util / ancho;
        ancho *= factor;
        alto *= factor;
    }
    // Cuadro de texto: se diseña el texto dentro, con los márgenes
    // internos de Word (2.5 mm a los lados, 1.25 mm arriba y abajo);
    // si el texto no cabe, la forma crece como hace Word.
    let mut lineas: Vec<Linea> = Vec::new();
    if forma.tipo == TipoForma::CuadroTexto {
        let m_lado = 2.5;
        let m_arriba = 1.25;
        let m_abajo = 1.25;
        let (ls, y_final) = diseniar_parrafos(
            &forma.parrafos,
            fuentes,
            pagina.margen_izquierdo_mm + m_lado,
            0.0,
            (ancho - 2.0 * m_lado).max(5.0),
        );
        let alto_texto = y_final + m_arriba + m_abajo;
        if alto_texto > alto {
            alto = alto_texto;
        }
        lineas = ls;
        for l in lineas.iter_mut() {
            l.y_mm += m_arriba;
        }
    }
    // Una forma en línea ocupa al menos la altura de un renglón del
    // párrafo, como en Word: el párrafo tiene su caja de línea
    // aunque la forma sea más baja (una línea de alto 0, por
    // ejemplo). En ese caso la base de la forma queda en la línea
    // base del texto, no pegada a la forma anterior.
    let alto_renglon = pt_a_mm(fuentes.altura_linea_pt("", 11.0));
    let mut y_forma = *y;
    let alto_reserva = if alto >= alto_renglon {
        alto
    } else {
        y_forma = *y + (pt_a_mm(fuentes.ascenso_pt("", false, false, 11.0)) - alto);
        alto_renglon
    };
    if *y + alto_reserva > notas.limite(pagina) && !pagina_vacia(paginas.last().unwrap()) {
        let despl = y_forma - *y;
        notas.nueva_pagina(paginas, pagina);
        *y = pagina.margen_superior_mm;
        y_forma = *y + despl;
    }
    let mut lineas_abs = lineas;
    for l in lineas_abs.iter_mut() {
        l.y_mm += y_forma;
    }
    paginas.last_mut().unwrap().formas.push(FormaDisenada {
        tipo: forma.tipo,
        x_mm: pagina.margen_izquierdo_mm,
        y_mm: y_forma,
        ancho_mm: ancho,
        alto_mm: alto,
        relleno: forma.relleno.clone(),
        borde_color: forma.borde_color.clone(),
        borde_ancho_pt: forma.borde_ancho_pt,
        volteo_h: forma.volteo_h,
        volteo_v: forma.volteo_v,
        lineas: lineas_abs,
    });
    *y += alto_reserva;
}

/// Emite una fila en la página actual, desplazando sus renglones a
/// la y de la fila (más el margen superior de celda). Crea el
/// fragmento de tabla de la página si todavía no existe.
#[allow(clippy::too_many_arguments)]
fn emitir_fila_tabla(
    paginas: &mut Vec<PaginaDisenada>,
    frag_idx: &mut Option<usize>,
    celdas: &[CeldaDisenada],
    alto: f32,
    es_encabezado: bool,
    y_fila: f32,
    margen_sup: f32,
    x_tabla: f32,
    ancho_tabla: f32,
    bordes: &BordesTabla,
    es_primer_fragmento: bool,
) {
    let mut celdas_abs: Vec<CeldaDisenada> = Vec::new();
    for c in celdas {
        let mut lineas = c.lineas.clone();
        for l in lineas.iter_mut() {
            l.y_mm += y_fila + margen_sup;
        }
        celdas_abs.push(CeldaDisenada {
            lineas,
            x_mm: c.x_mm,
            ancho_mm: c.ancho_mm,
            sombreado: c.sombreado.clone(),
            grid_span: c.grid_span,
            bordes: c.bordes.clone(),
        });
    }
    let idx = match *frag_idx {
        Some(i) => i,
        None => {
            paginas.last_mut().unwrap().tablas.push(TablaDisenada {
                filas: Vec::new(),
                x_mm: x_tabla,
                ancho_mm: ancho_tabla,
                bordes: bordes.clone(),
                es_primer_fragmento,
                es_ultimo_fragmento: false,
            });
            let i = paginas.last().unwrap().tablas.len() - 1;
            *frag_idx = Some(i);
            i
        }
    };
    paginas.last_mut().unwrap().tablas[idx].filas.push(FilaDisenada {
        celdas: celdas_abs,
        y_mm: y_fila,
        alto_mm: alto,
        es_encabezado,
    });
}

/// Un renglón antes de colocarlo: palabras sin posición.
struct Renglon {
    palabras: Vec<Palabra>,
    tamano_max_pt: f32,
    /// Familia de la palabra más grande (para el alto de línea).
    familia_max: String,
}

/// Corta un párrafo en renglones que quepan en el ancho útil.
/// `primera_linea_mm` es la sangría de primera línea: el primer
/// renglón dispone de menos ancho y empieza más a la derecha.
fn cortar_parrafo(
    parrafo: &Parrafo,
    fuentes: &Fuentes,
    ancho_util_mm: f32,
    primera_linea_mm: f32,
) -> Vec<Renglon> {
    // Aplana las corridas en palabras, respetando los saltos de línea.
    // `termina_en_espacio` recuerda si el texto anterior acabó en un
    // espacio, para no inventar huecos en los bordes entre corridas.
    let mut atomos: Vec<Atomo> = Vec::new();
    let mut termina_en_espacio = true;
    for corrida in &parrafo.corridas {
        let mut resto = corrida.texto.as_str();
        loop {
            match resto.find('\n') {
                Some(pos) => {
                    agregar_palabras(&mut atomos, &resto[..pos], corrida, fuentes, &mut termina_en_espacio);
                    atomos.push(Atomo::Salto);
                    termina_en_espacio = true;
                    resto = &resto[pos + 1..];
                }
                None => {
                    agregar_palabras(&mut atomos, resto, corrida, fuentes, &mut termina_en_espacio);
                    break;
                }
            }
        }
    }

    let mut renglones: Vec<Renglon> = Vec::new();
    let mut actual: Vec<Palabra> = Vec::new();
    let mut ancho_actual: f32 = 0.0;
    let mut tamano_max: f32 = 0.0;
    let mut familia_max = String::new();

    let ancho_espacio = |p: &Palabra, fuentes: &Fuentes| {
        pt_a_mm(fuentes.ancho_texto_pt(&p.fuente, " ", p.negrita, p.cursiva, p.tamano_pt))
    };

    for atomo in atomos {
        match atomo {
            Atomo::Salto => {
                renglones.push(terminar_renglon(
                    &mut actual,
                    &mut tamano_max,
                    &mut familia_max,
                ));
                ancho_actual = 0.0;
            }
            Atomo::Palabra(p) => {
                // El primer renglón tiene menos ancho por la
                // sangría de primera línea.
                let ancho_max = if renglones.is_empty() {
                    (ancho_util_mm - primera_linea_mm).max(5.0)
                } else {
                    ancho_util_mm
                };
                let espacio = if actual.is_empty() || !p.espacio_antes {
                    0.0
                } else {
                    ancho_espacio(actual.last().unwrap(), fuentes)
                };
                if !actual.is_empty() && ancho_actual + espacio + p.ancho_mm > ancho_max {
                    renglones.push(terminar_renglon(
                        &mut actual,
                        &mut tamano_max,
                        &mut familia_max,
                    ));
                    ancho_actual = 0.0;
                }
                if !actual.is_empty() && p.espacio_antes {
                    ancho_actual += ancho_espacio(actual.last().unwrap(), fuentes);
                }
                ancho_actual += p.ancho_mm;
                if p.tamano_pt > tamano_max {
                    tamano_max = p.tamano_pt;
                    familia_max = p.fuente.clone();
                }
                actual.push(p);
            }
        }
    }
    if !actual.is_empty() || renglones.is_empty() {
        renglones.push(terminar_renglon(
            &mut actual,
            &mut tamano_max,
            &mut familia_max,
        ));
    }
    let _ = ancho_actual;
    renglones
}

enum Atomo {
    Palabra(Palabra),
    Salto,
}

/// Parte el texto de una corrida en palabras medidas, anotando en
/// cada una si antes de ella había un espacio en el texto original.
/// `termina_en_espacio` entra con el estado del fragmento anterior
/// y sale con el estado al final de este fragmento.
fn agregar_palabras(atomos: &mut Vec<Atomo>, texto: &str, corrida: &crate::modelo::Corrida, fuentes: &Fuentes, termina_en_espacio: &mut bool) {
    let mut inicio: Option<usize> = None;
    let mut espacio_antes = *termina_en_espacio;
    for (i, c) in texto.char_indices() {
        if c.is_whitespace() {
            if let Some(s) = inicio.take() {
                empujar_palabra(atomos, &texto[s..i], espacio_antes, corrida, fuentes);
                espacio_antes = true;
            }
            *termina_en_espacio = true;
        } else {
            if inicio.is_none() {
                inicio = Some(i);
            }
            *termina_en_espacio = false;
        }
    }
    if let Some(s) = inicio.take() {
        empujar_palabra(atomos, &texto[s..], espacio_antes, corrida, fuentes);
    }
}

/// Añade una palabra medida a la lista de átomos.
fn empujar_palabra(atomos: &mut Vec<Atomo>, palabra: &str, espacio_antes: bool, corrida: &crate::modelo::Corrida, fuentes: &Fuentes) {
    let fuente = fuentes.clave(&corrida.fuente);
    let ancho_pt = fuentes.ancho_texto_pt(&fuente, palabra, corrida.negrita, corrida.cursiva, corrida.tamano_pt);
    atomos.push(Atomo::Palabra(Palabra {
        texto: palabra.to_string(),
        negrita: corrida.negrita,
        cursiva: corrida.cursiva,
        fuente,
        subrayado: corrida.subrayado,
        tamano_pt: corrida.tamano_pt,
        color: corrida.color.clone(),
        nota_pie: corrida.nota_pie,
        x_mm: 0.0,
        ancho_mm: pt_a_mm(ancho_pt),
        espacio_antes,
    }));
}

fn terminar_renglon(
    actual: &mut Vec<Palabra>,
    tamano_max: &mut f32,
    familia_max: &mut String,
) -> Renglon {
    let r = Renglon {
        palabras: std::mem::take(actual),
        tamano_max_pt: if *tamano_max > 0.0 { *tamano_max } else { 11.0 },
        familia_max: std::mem::take(familia_max),
    };
    *tamano_max = 0.0;
    r
}

/// Coloca las palabras de un renglón según la alineación.
fn colocar_renglon(
    renglon: &Renglon,
    fuentes: &Fuentes,
    alineacion: Alineacion,
    ultimo: bool,
    margen_izq_mm: f32,
    ancho_util_mm: f32,
    y_mm: f32,
    alto_mm: f32,
) -> Linea {
    let mut palabras = renglon.palabras.clone();
    if palabras.is_empty() {
        return Linea {
            palabras,
            y_mm,
            alto_mm,
        };
    }

    // Ancho del renglón: palabras + espacios entre ellas, medidos
    // con la fuente de la palabra anterior, igual que al cortar.
    // Las palabras pegadas (sin espacio antes) no aportan hueco.
    let mut ancho_total = 0.0f32;
    for p in palabras.iter() {
        ancho_total += p.ancho_mm;
    }
    for w in palabras.windows(2) {
        if w[1].espacio_antes {
            ancho_total += espacio_entre(&w[0], fuentes);
        }
    }

    let mut x = margen_izq_mm;
    let mut extra_entre = 0.0f32;
    match alineacion {
        Alineacion::Izquierda => {}
        Alineacion::Centro => {
            x += (ancho_util_mm - ancho_total) / 2.0;
        }
        Alineacion::Derecha => {
            x += ancho_util_mm - ancho_total;
        }
        Alineacion::Justificado => {
            // Solo se estiran los huecos donde había un espacio real.
            let huecos_estirables = palabras.windows(2).filter(|w| w[1].espacio_antes).count();
            if !ultimo && huecos_estirables > 0 {
                extra_entre = (ancho_util_mm - ancho_total) / huecos_estirables as f32;
            }
        }
    }

    // Anchos de los huecos entre palabras, calculados antes de mover.
    let mut huecos: Vec<f32> = Vec::new();
    for w in palabras.windows(2) {
        if w[1].espacio_antes {
            huecos.push(espacio_entre(&w[0], fuentes) + extra_entre);
        } else {
            huecos.push(0.0);
        }
    }
    for (i, p) in palabras.iter_mut().enumerate() {
        if i > 0 {
            x += huecos[i - 1];
        }
        p.x_mm = x;
        x += p.ancho_mm;
    }

    Linea {
        palabras,
        y_mm,
        alto_mm,
    }
}

/// Ancho de un espacio medido con la fuente de la palabra anterior.
fn espacio_entre(p: &Palabra, fuentes: &Fuentes) -> f32 {
    pt_a_mm(fuentes.ancho_texto_pt(&p.fuente, " ", p.negrita, p.cursiva, p.tamano_pt))
}
