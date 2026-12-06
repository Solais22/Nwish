//! Lectura de .docx: abre el ZIP, lee word/document.xml y lo
//! convierte al modelo del motor. Aplica los estilos de styles.xml
//! (el formato directo gana sobre el estilo), resuelve las listas
//! de numbering.xml, lee las tablas con sus bordes y sombreado, las
//! imágenes incrustadas y los encabezados y pies (con el campo de
//! número de página).

use crate::estilos::{
    atributo, leer_borde, leer_ppr_elemento, leer_rpr_elemento, Estilos, FormatoCorrida,
    FormatoParrafo,
};
use crate::fuentes::pt_a_mm;
use crate::modelo::{
    Alineacion, Bloque, BordesTabla, CeldaTabla, Corrida, Documento, FilaTabla, Forma,
    Imagen, Marcador, Pagina, Parrafo, Tabla, TipoForma,
};
use crate::numeracion::{FormatoNivel, Numeracion};
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::QName;
use quick_xml::Reader;
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::io::Cursor;
use std::io::Read;

/// Un párrafo terminado de leer, con las imágenes y formas que
/// llevaba dentro y los datos para el espaciado contextual.
pub struct ParrafoTerminado {
    pub parrafo: Parrafo,
    pub imagenes: Vec<Imagen>,
    pub formas: Vec<Forma>,
    /// El párrafo pide espaciado contextual (w:contextualSpacing).
    pub contextual: bool,
    /// El id del estilo de párrafo, si tenía.
    pub estilo: Option<String>,
}

/// Estado del análisis de párrafos: todo lo que el bucle de
/// eventos necesita recordar entre un w:p y el siguiente. Se usa
/// para el cuerpo del documento y para los encabezados y pies.
struct LectorParrafos<'a> {
    estilos: &'a Estilos,
    numeracion: &'a Numeracion,
    /// Medios: id de relación -> bytes de la imagen.
    medios: &'a HashMap<String, Vec<u8>>,
    /// Contadores de listas: (numId, nivel) -> último número usado.
    contadores: HashMap<(u32, u32), u32>,
    /// Avisos acumulados durante la lectura.
    pub avisos: Vec<String>,
    /// Estilos ya avisados, para no repetir el aviso por párrafo.
    avisados: HashSet<String>,
    // Estado del párrafo en curso.
    parrafo: Option<Parrafo>,
    p_directo: FormatoParrafo,
    p_estilo: Option<String>,
    p_marca: FormatoCorrida,
    p_num_directo: Option<(u32, u32)>,
    corrida: Option<Corrida>,
    r_directo: FormatoCorrida,
    r_estilo: Option<String>,
    en_prop_parrafo: bool,
    en_prop_corrida: bool,
    en_num_pr: bool,
    num_id: Option<u32>,
    num_ilvl: Option<u32>,
    en_texto: bool,
    // Imagen (w:drawing) dentro del párrafo en curso.
    en_dibujo: bool,
    /// Profundidad del dibujo que se está capturando (1 = el
    /// propio w:drawing). Mientras se captura, los eventos no
    /// tocan el estado del párrafo: el dibujo se analiza aparte.
    prof_dibujo: u32,
    /// XML crudo del dibujo en curso, reconstruido evento a evento.
    xml_dibujo: Vec<u8>,
    imagenes: Vec<Imagen>,
    formas: Vec<Forma>,
    // Referencia de nota al pie (w:footnoteReference) dentro de
    // la corrida en curso: id de la nota en footnotes.xml.
    nota_pie_pendiente: Option<u32>,
    /// Notas al pie: id en footnotes.xml -> número que se muestra
    /// (1, 2, ...), en orden de aparición en el cuerpo.
    mapa_notas: HashMap<u32, u32>,
    contador_notas: u32,
    // Campo de número de página (w:fldChar PAGE).
    en_instr_text: bool,
    campo_pagina_pendiente: bool,
    corrida_numero_pagina: bool,
    /// Dentro del resultado en caché de un campo PAGE (entre
    /// `separate` y `end`): ese texto se descarta, el diseño pone
    /// el número real.
    en_resultado_campo: bool,
    /// Ya se emitió la corrida marcador del campo PAGE en curso.
    numero_pagina_emitido: bool,
}

impl<'a> LectorParrafos<'a> {
    fn new(
        estilos: &'a Estilos,
        numeracion: &'a Numeracion,
        medios: &'a HashMap<String, Vec<u8>>,
    ) -> Self {
        LectorParrafos {
            estilos,
            numeracion,
            medios,
            contadores: HashMap::new(),
            avisos: Vec::new(),
            avisados: HashSet::new(),
            parrafo: None,
            p_directo: FormatoParrafo::default(),
            p_estilo: None,
            p_marca: FormatoCorrida::default(),
            p_num_directo: None,
            corrida: None,
            r_directo: FormatoCorrida::default(),
            r_estilo: None,
            en_prop_parrafo: false,
            en_prop_corrida: false,
            en_num_pr: false,
            num_id: None,
            num_ilvl: None,
            en_texto: false,
            en_dibujo: false,
            prof_dibujo: 0,
            xml_dibujo: Vec::new(),
            imagenes: Vec::new(),
            formas: Vec::new(),
            nota_pie_pendiente: None,
            mapa_notas: HashMap::new(),
            contador_notas: 0,
            en_instr_text: false,
            campo_pagina_pendiente: false,
            corrida_numero_pagina: false,
            en_resultado_campo: false,
            numero_pagina_emitido: false,
        }
    }

    /// Evento de inicio de elemento.
    fn inicio(&mut self, e: &BytesStart) {
        // Mientras se captura un dibujo, los eventos solo se
        // acumulan como XML crudo: no tocan el párrafo en curso
        // (el cuadro de texto trae sus propios w:p dentro).
        if self.en_dibujo {
            self.xml_dibujo.extend_from_slice(b"<");
            self.xml_dibujo.extend_from_slice(e.as_ref());
            self.xml_dibujo.extend_from_slice(b">");
            self.prof_dibujo += 1;
            return;
        }
        match e.name() {
            QName(b"w:p") => {
                self.parrafo = Some(Parrafo::default());
                self.p_directo = FormatoParrafo::default();
                self.p_estilo = None;
                self.p_marca = FormatoCorrida::default();
                self.p_num_directo = None;
                self.imagenes = Vec::new();
                self.formas = Vec::new();
            }
            QName(b"w:pPr") => self.en_prop_parrafo = true,
            QName(b"w:rPr") => self.en_prop_corrida = true,
            QName(b"w:numPr") if self.en_prop_parrafo => {
                self.en_num_pr = true;
                self.num_id = None;
                self.num_ilvl = None;
            }
            QName(b"w:r") => {
                self.corrida = Some(Corrida::default());
                self.r_directo = FormatoCorrida::default();
                self.r_estilo = None;
                // La primera corrida del resultado en caché de un
                // campo PAGE es el marcador del número de página.
                self.corrida_numero_pagina =
                    self.en_resultado_campo && !self.numero_pagina_emitido;
            }
            QName(b"w:t") => self.en_texto = true,
            QName(b"w:instrText") => self.en_instr_text = true,
            QName(b"w:drawing") => {
                // Empieza la captura del dibujo (imagen o forma).
                self.en_dibujo = true;
                self.prof_dibujo = 1;
                self.xml_dibujo = Vec::new();
                self.xml_dibujo.extend_from_slice(b"<");
                self.xml_dibujo.extend_from_slice(e.as_ref());
                self.xml_dibujo.extend_from_slice(b">");
            }
            _ => {
                if self.en_prop_corrida {
                    if self.en_prop_parrafo {
                        leer_rpr_elemento(e.name().as_ref(), e, &mut self.p_marca);
                    } else {
                        leer_rpr_elemento(e.name().as_ref(), e, &mut self.r_directo);
                    }
                } else if self.en_prop_parrafo {
                    leer_ppr_elemento(e.name().as_ref(), e, &mut self.p_directo);
                }
            }
        }
    }

    /// Evento de elemento vacío.
    fn vacio(&mut self, e: &BytesStart) {
        // Dentro de un dibujo, el elemento vacío también se captura.
        if self.en_dibujo {
            self.xml_dibujo.extend_from_slice(b"<");
            self.xml_dibujo.extend_from_slice(e.as_ref());
            self.xml_dibujo.extend_from_slice(b"/>");
            return;
        }
        match e.name() {
            QName(b"w:pStyle") if self.en_prop_parrafo => {
                if let Some(v) = atributo(e, b"w:val") {
                    self.p_estilo = Some(v);
                }
            }
            QName(b"w:rStyle") if self.en_prop_corrida => {
                if let Some(v) = atributo(e, b"w:val") {
                    self.r_estilo = Some(v);
                }
            }
            QName(b"w:numId") if self.en_num_pr => {
                if let Some(v) = atributo(e, b"w:val") {
                    self.num_id = v.parse::<u32>().ok();
                }
            }
            QName(b"w:ilvl") if self.en_num_pr => {
                if let Some(v) = atributo(e, b"w:val") {
                    self.num_ilvl = v.parse::<u32>().ok();
                }
            }
            QName(b"w:tab") => {
                if let Some(c) = self.corrida.as_mut() {
                    c.texto.push_str("    ");
                }
            }
            QName(b"w:br") => {
                if let Some(c) = self.corrida.as_mut() {
                    c.texto.push('\n');
                }
            }
            QName(b"w:footnoteReference") => {
                // Referencia de nota al pie en la corrida en curso.
                if let Some(v) = atributo(e, b"w:id") {
                    if let Ok(id) = v.parse::<u32>() {
                        self.nota_pie_pendiente = Some(id);
                    }
                }
            }
            QName(b"w:fldChar") => {
                // Límites del resultado en caché de un campo PAGE.
                if let Some(tipo) = atributo(e, b"w:fldCharType") {
                    if tipo == "separate" && self.campo_pagina_pendiente {
                        self.en_resultado_campo = true;
                        self.numero_pagina_emitido = false;
                    } else if tipo == "end" {
                        if self.campo_pagina_pendiente && !self.numero_pagina_emitido {
                            // Campo PAGE sin resultado en caché: la
                            // corrida del propio `end` hace de marcador.
                            self.corrida_numero_pagina = true;
                        }
                        self.en_resultado_campo = false;
                        self.campo_pagina_pendiente = false;
                    }
                }
            }
            _ => {
                if self.en_prop_corrida {
                    if self.en_prop_parrafo {
                        leer_rpr_elemento(e.name().as_ref(), e, &mut self.p_marca);
                    } else {
                        leer_rpr_elemento(e.name().as_ref(), e, &mut self.r_directo);
                    }
                } else if self.en_prop_parrafo {
                    leer_ppr_elemento(e.name().as_ref(), e, &mut self.p_directo);
                }
            }
        }
    }

    /// Evento de texto.
    fn texto(&mut self, texto: &str) {
        // El texto dentro de un dibujo es parte de su XML crudo:
        // se vuelve a escapar para que el XML siga siendo válido.
        if self.en_dibujo {
            for c in texto.chars() {
                match c {
                    '&' => self.xml_dibujo.extend_from_slice(b"&amp;"),
                    '<' => self.xml_dibujo.extend_from_slice(b"&lt;"),
                    '>' => self.xml_dibujo.extend_from_slice(b"&gt;"),
                    _ => {
                        let mut b = [0u8; 4];
                        self.xml_dibujo
                            .extend_from_slice(c.encode_utf8(&mut b).as_bytes());
                    }
                }
            }
            return;
        }
        if self.en_texto {
            if let Some(c) = self.corrida.as_mut() {
                // El texto en caché del campo PAGE se descarta: el
                // número real lo pone el diseño.
                if !self.en_resultado_campo {
                    c.texto.push_str(texto);
                }
            }
        } else if self.en_instr_text && texto.contains("PAGE") {
            self.campo_pagina_pendiente = true;
        }
    }

    /// Evento de fin de elemento. Devuelve el párrafo terminado
    /// cuando se cierra un w:p.
    fn fin(&mut self, nombre: &[u8]) -> Option<ParrafoTerminado> {
        // Cierre de un elemento dentro de un dibujo: se captura y,
        // al cerrarse el propio w:drawing, se analiza el dibujo.
        if self.en_dibujo {
            self.xml_dibujo.extend_from_slice(b"</");
            self.xml_dibujo.extend_from_slice(nombre);
            self.xml_dibujo.extend_from_slice(b">");
            self.prof_dibujo = self.prof_dibujo.saturating_sub(1);
            if self.prof_dibujo == 0 {
                self.en_dibujo = false;
                let xml = std::mem::take(&mut self.xml_dibujo);
                match parse_drawing(
                    &xml,
                    self.estilos,
                    self.numeracion,
                    self.medios,
                ) {
                    Ok((imagenes, formas, avisos)) => {
                        self.imagenes.extend(imagenes);
                        self.formas.extend(formas);
                        self.avisos.extend(avisos);
                    }
                    Err(e) => {
                        self.avisos.push(format!(
                            "dibujo no entendido ({}), se ignora",
                            e
                        ));
                    }
                }
            }
            return None;
        }
        match nombre {
            b"w:pPr" => self.en_prop_parrafo = false,
            b"w:rPr" => self.en_prop_corrida = false,
            b"w:numPr" => {
                self.en_num_pr = false;
                if let Some(n) = self.num_id {
                    self.p_num_directo = Some((n, self.num_ilvl.unwrap_or(0)));
                }
            }
            b"w:t" => self.en_texto = false,
            b"w:instrText" => self.en_instr_text = false,
            b"w:drawing" => {
                // El dibujo se analiza al cerrar (ver arriba).
            }
            b"w:r" => {
                if let Some(mut c) = self.corrida.take() {
                    let es_numero = self.corrida_numero_pagina;
                    self.corrida_numero_pagina = false;
                    if es_numero {
                        self.numero_pagina_emitido = true;
                    }
                    // Referencia de nota al pie: la corrida lleva el
                    // número que se muestra, en superíndice.
                    let es_nota = self.nota_pie_pendiente.take();
                    if let Some(id) = es_nota {
                        let numero = *self.mapa_notas.entry(id).or_insert_with(|| {
                            self.contador_notas += 1;
                            self.contador_notas
                        });
                        if c.texto.is_empty() {
                            c.texto = numero.to_string();
                        }
                        c.nota_pie = Some(numero);
                        c.superindice = true;
                    }
                    if !c.texto.is_empty() || es_numero || es_nota.is_some() {
                        // Resolución de la corrida: valores por
                        // defecto -> estilo de párrafo -> marca
                        // de párrafo -> estilo de carácter ->
                        // formato directo (el directo gana).
                        let mut base = self.estilos.doc_defaults_corrida.clone();
                        if let Some(id) = &self.p_estilo {
                            if self.estilos.existe(id) {
                                base = base
                                    .combinar(&self.estilos.formato_corrida(id, false));
                            }
                        }
                        base = base.combinar(&self.p_marca);
                        if let Some(id) = &self.r_estilo {
                            if self.estilos.existe(id) {
                                base = base
                                    .combinar(&self.estilos.formato_corrida(id, true));
                            } else if self.avisados.insert(format!("c:{}", id)) {
                                self.avisos.push(format!(
                                    "estilo de carácter '{}' no encontrado, se ignora",
                                    id
                                ));
                            }
                        }
                        base = base.combinar(&self.r_directo);
                        c.negrita = base.negrita.unwrap_or(false);
                        c.cursiva = base.cursiva.unwrap_or(false);
                        c.fuente = base.fuente.clone().unwrap_or_default();
                        c.subrayado = base.subrayado.unwrap_or(false);
                        c.tamano_pt = base.tamano_pt.unwrap_or(11.0);
                        c.color = base.color;
                        c.numero_pagina = es_numero;
                        // Superíndice (del estilo o de la referencia
                        // de nota): más pequeño; al dibujarlo queda
                        // levantado, como en Word.
                        c.superindice =
                            c.superindice || base.superindice.unwrap_or(false);
                        if c.superindice {
                            c.tamano_pt *= 0.7;
                        }
                        if es_numero {
                            c.texto.clear();
                        }
                        if let Some(p) = self.parrafo.as_mut() {
                            p.corridas.push(c);
                        }
                    }
                }
            }
            b"w:p" => {
                if let Some(mut p) = self.parrafo.take() {
                    // Resolución del párrafo: valores por defecto
                    // -> estilo de párrafo -> formato directo.
                    let mut base = self.estilos.doc_defaults_parrafo.clone();
                    if let Some(id) = &self.p_estilo {
                        if self.estilos.existe(id) {
                            base = base.combinar(&self.estilos.formato_parrafo(id));
                        } else if self.avisados.insert(format!("p:{}", id)) {
                            self.avisos.push(format!(
                                "estilo de párrafo '{}' no encontrado, se ignora",
                                id
                            ));
                        }
                    }
                    base = base.combinar(&self.p_directo);
                    p.alineacion = base.alineacion.unwrap_or(Alineacion::Izquierda);
                    p.espacio_antes_pt = base.espacio_antes_pt.unwrap_or(0.0);
                    p.espacio_despues_pt = base.espacio_despues_pt.unwrap_or(0.0);
                    p.interlineado = base.interlineado.unwrap_or(0.0);
                    p.sangria_izq_mm = pt_a_mm(base.sangria_izq_pt.unwrap_or(0.0));
                    p.sangria_colgante_mm =
                        pt_a_mm(base.sangria_colgante_pt.unwrap_or(0.0));
                    // Primera línea: positiva sangra solo la primera
                    // línea a la derecha; negativa es una sangría
                    // colgante escrita a la antigua (si no hay hanging).
                    let primera = base.sangria_primera_linea_pt.unwrap_or(0.0);
                    if primera > 0.0 {
                        p.sangria_primera_linea_mm = pt_a_mm(primera);
                    } else if primera < 0.0 && base.sangria_colgante_pt.is_none() {
                        p.sangria_colgante_mm = pt_a_mm(-primera);
                    }
                    let contextual = base.contextual_spacing.unwrap_or(false);

                    // Numeración: la directa gana sobre la del
                    // estilo; el nivel directo gana sobre el del
                    // estilo.
                    let num = self.p_num_directo.or_else(|| {
                        base.num_id.map(|n| (n, base.ilvl.unwrap_or(0)))
                    });
                    if let Some((num_id, ilvl)) = num {
                        match self.numeracion.nivel(num_id, ilvl) {
                            Some(nivel) => {
                                if self.p_directo.sangria_izq_pt.is_none() {
                                    p.sangria_izq_mm = pt_a_mm(nivel.izquierda_pt);
                                }
                                if self.p_directo.sangria_colgante_pt.is_none() {
                                    p.sangria_colgante_mm = pt_a_mm(nivel.colgante_pt);
                                }
                                let tamano = p
                                    .corridas
                                    .first()
                                    .map(|c| c.tamano_pt)
                                    .unwrap_or(11.0);
                                let color =
                                    p.corridas.first().and_then(|c| c.color.clone());
                                let texto = if nivel.formato == FormatoNivel::Bullet {
                                    Numeracion::texto_vineta(nivel)
                                } else {
                                    let inicio =
                                        self.numeracion.inicio(num_id, ilvl, nivel);
                                    let contador = self
                                        .contadores
                                        .entry((num_id, ilvl))
                                        .or_insert(inicio.saturating_sub(1));
                                    *contador += 1;
                                    self.contadores.retain(|(n, l), _| {
                                        !(*n == num_id && *l > ilvl)
                                    });
                                    self.numeracion.formatear_texto(
                                        nivel, num_id, ilvl, &self.contadores,
                                    )
                                };
                                p.marcador = Some(Marcador {
                                    texto,
                                    tamano_pt: tamano,
                                    color,
                                });
                            }
                            None => {
                                self.avisos.push(format!(
                                    "lista numId {} nivel {} sin definición, se ignora la viñeta",
                                    num_id, ilvl
                                ));
                            }
                        }
                    }

                    return Some(ParrafoTerminado {
                        parrafo: p,
                        imagenes: std::mem::take(&mut self.imagenes),
                        formas: std::mem::take(&mut self.formas),
                        contextual,
                        estilo: self.p_estilo.clone(),
                    });
                }
            }
            _ => {}
        }
        None
    }

    /// Lee un fragmento XML (p. ej. un encabezado o pie) y devuelve
    /// sus párrafos. Las imágenes se ignoran con un aviso.
    fn leer_fragmento(&mut self, xml: &[u8]) -> Result<Vec<Parrafo>, Box<dyn Error>> {
        let mut lector = Reader::from_reader(Cursor::new(xml));
        lector.config_mut().trim_text(false);
        let mut parrafos = Vec::new();
        let mut buf = Vec::new();
        loop {
            match lector.read_event_into(&mut buf)? {
                Event::Start(ref e) => self.inicio(e),
                Event::Empty(ref e) => self.vacio(e),
                Event::Text(ref e) => self.texto(&e.unescape()?),
                Event::End(ref e) => {
                    if let Some(term) = self.fin(e.name().as_ref()) {
                        if !term.imagenes.is_empty() {
                            self.avisos.push(
                                "imagen en encabezado o pie, no se convierte".to_string(),
                            );
                        }
                        if !term.formas.is_empty() {
                            self.avisos.push(
                                "forma en encabezado o pie, no se convierte".to_string(),
                            );
                        }
                        parrafos.push(term.parrafo);
                    }
                }
                Event::Eof => break,
                _ => {}
            }
            buf.clear();
        }
        Ok(parrafos)
    }
}

/// Analiza un dibujo (w:drawing) ya capturado como XML: saca la
/// imagen (a:blip) y las formas simples (a:sp, wps:wsp).
/// Devuelve imágenes, formas y avisos.
fn parse_drawing(
    xml: &[u8],
    estilos: &Estilos,
    numeracion: &Numeracion,
    medios: &HashMap<String, Vec<u8>>,
) -> Result<(Vec<Imagen>, Vec<Forma>, Vec<String>), Box<dyn Error>> {
    let mut lector = Reader::from_reader(Cursor::new(xml));
    lector.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut imagenes = Vec::new();
    let mut formas: Vec<Forma> = Vec::new();
    let mut avisos: Vec<String> = Vec::new();

    let mut extent: Option<(f32, f32)> = None;
    let mut anclada = false;
    let mut embed: Option<String> = None;

    // Forma en curso.
    let mut en_forma = false;
    let mut prst: Option<String> = None;
    let mut relleno: Option<String> = None;
    let mut borde_color: Option<String> = None;
    let mut borde_ancho_pt: f32 = 0.0;
    let mut hay_linea = false;
    let mut grad_fill = false;
    let mut blip_fill = false;
    let mut volteo_h = false;
    let mut volteo_v = false;
    let mut rotacion = false;
    let mut xfrm_ext: Option<(f32, f32)> = None;
    let mut en_ln = false;
    let mut en_solid_fill = false;
    let mut solid_fill_es_linea = false;
    let mut en_blip_fill = false;

    // Cuadro de texto en curso (a:txbx o wps:txbx).
    let mut en_txbx = false;
    let mut txbx_parrafos: Vec<Parrafo> = Vec::new();
    let mut lector_txbx = LectorParrafos::new(estilos, numeracion, medios);
    let mut aviso_txbx = false;

    macro_rules! emu_a_mm {
        ($v:expr) => {
            $v / 914400.0 * 25.4
        };
    }

    loop {
        match lector.read_event_into(&mut buf)? {
            Event::Start(ref e) => {
                match e.name() {
                    QName(b"wp:anchor") => anclada = true,
                    QName(b"a:sp") | QName(b"wps:wsp") => {
                        en_forma = true;
                        prst = None;
                        relleno = None;
                        borde_color = None;
                        borde_ancho_pt = 0.0;
                        hay_linea = false;
                        grad_fill = false;
                        blip_fill = false;
                        volteo_h = false;
                        volteo_v = false;
                        rotacion = false;
                        xfrm_ext = None;
                        txbx_parrafos = Vec::new();
                    }
                    QName(b"a:prstGeom") => {
                        if let Some(v) = atributo(e, b"prst") {
                            prst = Some(v);
                        }
                    }
                    QName(b"a:xfrm") => {
                        if let Some(v) = atributo(e, b"rot") {
                            if v.parse::<i32>().unwrap_or(0) != 0 {
                                rotacion = true;
                            }
                        }
                        if atributo(e, b"flipH").as_deref() == Some("1") {
                            volteo_h = true;
                        }
                        if atributo(e, b"flipV").as_deref() == Some("1") {
                            volteo_v = true;
                        }
                    }
                    QName(b"a:ln") => {
                        en_ln = true;
                        hay_linea = true;
                        borde_ancho_pt = atributo(e, b"w")
                            .and_then(|v| v.parse::<f32>().ok())
                            .map(|w| w / 12700.0)
                            .unwrap_or(1.0);
                    }
                    QName(b"a:solidFill") => {
                        en_solid_fill = true;
                        solid_fill_es_linea = en_ln;
                    }
                    QName(b"a:gradFill") => grad_fill = true,
                    QName(b"a:blipFill") => {
                        en_blip_fill = true;
                        blip_fill = true;
                    }
                    QName(b"a:txbx") | QName(b"wps:txbx") => en_txbx = true,
                    _ => {}
                }
                if en_txbx {
                    lector_txbx.inicio(e);
                }
            }
            Event::Empty(ref e) => {
                match e.name() {
                    QName(b"wp:extent") => {
                        let cx =
                            atributo(e, b"cx").and_then(|v| v.parse::<f32>().ok());
                        let cy =
                            atributo(e, b"cy").and_then(|v| v.parse::<f32>().ok());
                        if let (Some(cx), Some(cy)) = (cx, cy) {
                            extent = Some((emu_a_mm!(cx), emu_a_mm!(cy)));
                        }
                    }
                    QName(b"a:ext") => {
                        if en_forma && xfrm_ext.is_none() {
                            let cx = atributo(e, b"cx")
                                .and_then(|v| v.parse::<f32>().ok());
                            let cy = atributo(e, b"cy")
                                .and_then(|v| v.parse::<f32>().ok());
                            if let (Some(cx), Some(cy)) = (cx, cy) {
                                xfrm_ext = Some((emu_a_mm!(cx), emu_a_mm!(cy)));
                            }
                        }
                    }
                    QName(b"a:blip") => {
                        // El blip de un relleno de imagen no es una
                        // imagen suelta: se ignora aquí (aviso al
                        // cerrar la forma).
                        if !en_blip_fill {
                            if let Some(v) = atributo(e, b"r:embed") {
                                embed = Some(v);
                            }
                        }
                    }
                    QName(b"a:srgbClr") => {
                        if en_solid_fill {
                            if let Some(v) = atributo(e, b"val") {
                                if v.len() == 6
                                    && v.chars().all(|c| c.is_ascii_hexdigit())
                                {
                                    if solid_fill_es_linea {
                                        borde_color = Some(v);
                                    } else {
                                        relleno = Some(v);
                                    }
                                }
                            }
                        }
                    }
                    QName(b"a:noFill") => {
                        if en_solid_fill {
                            if solid_fill_es_linea {
                                borde_color = None;
                                borde_ancho_pt = 0.0;
                            } else {
                                relleno = None;
                            }
                        }
                    }
                    _ => {}
                }
                if en_txbx {
                    lector_txbx.vacio(e);
                }
            }
            Event::Text(ref e) => {
                if en_txbx {
                    lector_txbx.texto(&e.unescape()?);
                }
            }
            Event::End(ref e) => {
                if en_txbx {
                    if let Some(term) = lector_txbx.fin(e.name().as_ref()) {
                        if (!term.imagenes.is_empty() || !term.formas.is_empty())
                            && !aviso_txbx
                        {
                            aviso_txbx = true;
                            avisos.push(
                                "imagen o forma dentro de un cuadro de texto, no se convierte"
                                    .to_string(),
                            );
                        }
                        txbx_parrafos.push(term.parrafo);
                    }
                }
                match e.name() {
                    QName(b"a:ln") => en_ln = false,
                    QName(b"a:solidFill") => en_solid_fill = false,
                    QName(b"a:blipFill") => en_blip_fill = false,
                    QName(b"a:txbx") | QName(b"wps:txbx") => en_txbx = false,
                    QName(b"a:sp") | QName(b"wps:wsp") => {
                        // Cerrar la forma en curso.
                        let tamano = extent.or(xfrm_ext);
                        match tamano {
                            Some((ancho, alto)) => {
                                let es_texto = !txbx_parrafos.is_empty();
                                let tipo = if es_texto {
                                    TipoForma::CuadroTexto
                                } else {
                                    match prst.as_deref() {
                                        Some("ellipse") => TipoForma::Elipse,
                                        Some("line") => TipoForma::Linea,
                                        Some("roundRect") => {
                                            avisos.push(
                                                "forma de esquinas redondeadas, sale como rectángulo"
                                                    .to_string(),
                                            );
                                            TipoForma::Rectangulo
                                        }
                                        Some("rect") | None => TipoForma::Rectangulo,
                                        Some(otro) => {
                                            avisos.push(format!(
                                                "forma '{}' no entendida, sale como rectángulo",
                                                otro
                                            ));
                                            TipoForma::Rectangulo
                                        }
                                    }
                                };
                                if grad_fill && relleno.is_none() {
                                    avisos.push(
                                        "forma con relleno degradado, sale sin relleno"
                                            .to_string(),
                                    );
                                }
                                if blip_fill {
                                    avisos.push(
                                        "forma con relleno de imagen, sale sin relleno"
                                            .to_string(),
                                    );
                                }
                                if rotacion {
                                    avisos.push(
                                        "forma girada, se dibuja sin rotación".to_string(),
                                    );
                                }
                                formas.push(Forma {
                                    tipo,
                                    ancho_mm: ancho,
                                    alto_mm: alto,
                                    relleno: relleno.clone(),
                                    borde_color: borde_color.clone(),
                                    borde_ancho_pt: if hay_linea {
                                        borde_ancho_pt
                                    } else {
                                        0.0
                                    },
                                    parrafos: std::mem::take(&mut txbx_parrafos),
                                    anclada,
                                    volteo_h,
                                    volteo_v,
                                });
                            }
                            None => {
                                avisos.push("forma sin tamaño, se ignora".to_string());
                            }
                        }
                        en_forma = false;
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }

    // Imagen suelta del dibujo (a:blip fuera de un relleno).
    match (extent, embed) {
        (Some((ancho, alto)), Some(rid)) => match medios.get(&rid) {
            Some(bytes) => imagenes.push(Imagen {
                datos: bytes.clone(),
                ancho_mm: ancho,
                alto_mm: alto,
            }),
            None => avisos.push(format!(
                "imagen con relación '{}' no encontrada, se ignora",
                rid
            )),
        },
        (None, Some(_)) => {
            avisos.push("imagen sin tamaño (sin wp:extent), se ignora".to_string())
        }
        _ => {}
    }
    if anclada && !formas.is_empty() {
        avisos.push("forma anclada, se coloca en el flujo del texto".to_string());
    }

    Ok((imagenes, formas, avisos))
}

/// Lee word/footnotes.xml: número que se muestra -> párrafos de
/// la nota. Solo las notas referenciadas en el cuerpo (mapa_notas).
fn leer_notas_pie(
    xml: &[u8],
    estilos: &Estilos,
    numeracion: &Numeracion,
    medios: &HashMap<String, Vec<u8>>,
    mapa_notas: &HashMap<u32, u32>,
) -> (HashMap<u32, Vec<Parrafo>>, Vec<String>) {
    let mut resultado: HashMap<u32, Vec<Parrafo>> = HashMap::new();
    let mut avisos: Vec<String> = Vec::new();
    let mut lector = LectorParrafos::new(estilos, numeracion, medios);
    let mut lector_xml = Reader::from_reader(Cursor::new(xml));
    lector_xml.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut en_nota: Option<u32> = None;
    let mut sin_referencia: Vec<u32> = Vec::new();
    let mut aviso_dibujo = false;
    loop {
        match lector_xml.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                if e.name() == QName(b"w:footnote") {
                    let id = atributo(e, b"w:id").and_then(|v| v.parse::<u32>().ok());
                    let tipo = atributo(e, b"w:type").unwrap_or_default();
                    en_nota = match (id, tipo.as_str()) {
                        (Some(_), "separator") | (Some(_), "continuationSeparator") => {
                            None
                        }
                        (Some(id), _) => Some(id),
                        _ => None,
                    };
                } else {
                    lector.inicio(e);
                }
            }
            Ok(Event::Empty(ref e)) => {
                lector.vacio(e);
            }
            Ok(Event::Text(ref e)) => {
                if let Ok(t) = e.unescape() {
                    lector.texto(&t);
                }
            }
            Ok(Event::End(ref e)) => {
                if e.name() == QName(b"w:footnote") {
                    en_nota = None;
                } else if let Some(term) = lector.fin(e.name().as_ref()) {
                    if (!term.imagenes.is_empty() || !term.formas.is_empty())
                        && !aviso_dibujo
                    {
                        aviso_dibujo = true;
                        avisos.push(
                            "imagen o forma dentro de una nota al pie, no se convierte"
                                .to_string(),
                        );
                    }
                    if let Some(id) = en_nota {
                        match mapa_notas.get(&id) {
                            Some(&numero) => {
                                resultado
                                    .entry(numero)
                                    .or_default()
                                    .push(term.parrafo);
                            }
                            None => {
                                if !sin_referencia.contains(&id) {
                                    sin_referencia.push(id);
                                }
                            }
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            _ => {}
        }
        buf.clear();
    }
    for id in sin_referencia {
        avisos.push(format!(
            "nota al pie {} sin referencia en el texto, se ignora",
            id
        ));
    }
    (resultado, avisos)
}

/// Constructor de una tabla mientras se lee.
#[derive(Default)]
struct ConstructorTabla {
    estilo: Option<String>,
    bordes: BordesTabla,
    margenes: [Option<f32>; 4],
    grid: Vec<f32>,
    filas: Vec<FilaTabla>,
    fila_celdas: Vec<CeldaTabla>,
    fila_encabezado: bool,
    celda_parrafos: Vec<Parrafo>,
    celda_span: u32,
    celda_shd: Option<String>,
    celda_bordes: BordesTabla,
}

/// Lee las relaciones de word/_rels/document.xml.rels:
/// id -> (tipo, destino).
fn leer_rels(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
) -> Result<HashMap<String, (String, String)>, Box<dyn Error>> {
    let mut mapa = HashMap::new();
    if let Ok(mut archivo) = zip.by_name("word/_rels/document.xml.rels") {
        let mut xml = Vec::new();
        archivo.read_to_end(&mut xml)?;
        drop(archivo);
        let mut lector = Reader::from_reader(Cursor::new(xml));
        lector.config_mut().trim_text(false);
        let mut buf = Vec::new();
        loop {
            match lector.read_event_into(&mut buf)? {
                Event::Empty(ref e) if e.name() == QName(b"Relationship") => {
                    let id = atributo(e, b"Id");
                    let tipo = atributo(e, b"Type");
                    let destino = atributo(e, b"Target");
                    if let (Some(id), Some(tipo), Some(destino)) = (id, tipo, destino) {
                        mapa.insert(id, (tipo, destino));
                    }
                }
                Event::Eof => break,
                _ => {}
            }
            buf.clear();
        }
    }
    Ok(mapa)
}

/// Resuelve el destino de una relación (relativo a word/) en el
/// nombre de la parte dentro del ZIP.
fn resolver_parte(destino: &str) -> String {
    let t = destino.trim_start_matches('/');
    if let Some(r) = t.strip_prefix("../") {
        return r.to_string();
    }
    if t.starts_with("word/") {
        t.to_string()
    } else {
        format!("word/{}", t)
    }
}

/// Lee un .docx completo (bytes) y devuelve el Documento.
pub fn leer_docx(bytes: &[u8]) -> Result<Documento, Box<dyn Error>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;

    // Relaciones: encabezados, pies e imágenes.
    let rels = leer_rels(&mut zip)?;
    let mut medios: HashMap<String, Vec<u8>> = HashMap::new();
    for (id, (tipo, destino)) in &rels {
        if tipo.ends_with("/image") {
            let nombre = resolver_parte(destino);
            if let Ok(mut archivo) = zip.by_name(&nombre) {
                let mut datos = Vec::new();
                archivo.read_to_end(&mut datos)?;
                drop(archivo);
                medios.insert(id.clone(), datos);
            }
        }
    }

    // Estilos y numeración son opcionales: sin ellos todo es
    // formato directo y sin listas.
    let mut estilos = Estilos::default();
    if let Ok(mut archivo) = zip.by_name("word/styles.xml") {
        let mut xml = Vec::new();
        archivo.read_to_end(&mut xml)?;
        drop(archivo);
        estilos = Estilos::leer(&xml)?;
    }
    let mut numeracion = Numeracion::default();
    if let Ok(mut archivo) = zip.by_name("word/numbering.xml") {
        let mut xml = Vec::new();
        archivo.read_to_end(&mut xml)?;
        drop(archivo);
        numeracion = Numeracion::leer(&xml)?;
    }

    let mut archivo = zip.by_name("word/document.xml")?;
    let mut xml = Vec::new();
    archivo.read_to_end(&mut xml)?;
    drop(archivo);

    let mut lector = Reader::from_reader(Cursor::new(xml));
    lector.config_mut().trim_text(false);

    let mut documento = Documento {
        bloques: Vec::new(),
        pagina: Pagina::default(),
        encabezado: Vec::new(),
        pie: Vec::new(),
        notas_pie: HashMap::new(),
        dist_encabezado_mm: 12.7,
        dist_pie_mm: 12.7,
        avisos: Vec::new(),
    };
    documento.avisos.extend(estilos.avisos.drain(..));
    documento.avisos.extend(numeracion.avisos.drain(..));

    let mut lector_p = LectorParrafos::new(&estilos, &numeracion, &medios);

    // Estado de la tabla en curso.
    let mut tabla: Option<ConstructorTabla> = None;
    let mut profundidad_tabla: u32 = 0;
    let mut en_tbl_pr = false;
    let mut en_tbl_bordes = false;
    let mut en_tbl_cell_mar = false;
    let mut en_tbl_grid = false;
    let mut en_tr_pr = false;
    let mut en_tc_pr = false;
    let mut en_tc_bordes = false;
    let mut en_celda = false;
    let mut tabla_anidada_avisada = false;

    // Estado de la sección (encabezados y pies).
    let mut en_sect_pr = false;
    let mut header_ref: Option<String> = None;
    let mut footer_ref: Option<String> = None;

    // Avisos de dibujos y notas dentro de celdas (una sola vez).
    let mut aviso_forma_celda = false;
    let mut aviso_nota_celda = false;

    // Espaciado contextual entre párrafos seguidos del cuerpo.
    let mut ultimo_estilo: Option<String> = None;
    let mut ultimo_contextual = false;

    let mut buf = Vec::new();
    let en_tabla = |t: &Option<ConstructorTabla>| t.is_some();

    loop {
        let evento = lector.read_event_into(&mut buf)?;
        match evento {
            Event::Start(ref e) => match e.name() {
                QName(b"w:tbl") => {
                    if profundidad_tabla == 0 {
                        tabla = Some(ConstructorTabla::default());
                        ultimo_estilo = None;
                        ultimo_contextual = false;
                    } else if !tabla_anidada_avisada {
                        tabla_anidada_avisada = true;
                        documento.avisos.push(
                            "tabla anidada dentro de otra tabla: su texto sale como párrafos"
                                .to_string(),
                        );
                    }
                    profundidad_tabla += 1;
                }
                QName(b"w:tblPr") if en_tabla(&tabla) && profundidad_tabla == 1 => {
                    en_tbl_pr = true
                }
                QName(b"w:tblBorders") if en_tbl_pr => en_tbl_bordes = true,
                QName(b"w:tblCellMar") if en_tbl_pr => en_tbl_cell_mar = true,
                QName(b"w:tblGrid") if en_tabla(&tabla) && profundidad_tabla == 1 => {
                    en_tbl_grid = true
                }
                QName(b"w:tr") if en_tabla(&tabla) && profundidad_tabla == 1 => {
                    if let Some(t) = tabla.as_mut() {
                        t.fila_celdas = Vec::new();
                        t.fila_encabezado = false;
                    }
                }
                QName(b"w:trPr") if en_tabla(&tabla) && profundidad_tabla == 1 => {
                    en_tr_pr = true
                }
                QName(b"w:tc") if en_tabla(&tabla) && profundidad_tabla == 1 => {
                    en_celda = true;
                    if let Some(t) = tabla.as_mut() {
                        t.celda_parrafos = Vec::new();
                        t.celda_span = 1;
                        t.celda_shd = None;
                        t.celda_bordes = BordesTabla::default();
                    }
                }
                QName(b"w:tcPr") if en_celda => en_tc_pr = true,
                QName(b"w:tcBorders") if en_tc_pr => en_tc_bordes = true,
                QName(b"w:sectPr") => en_sect_pr = true,
                _ => lector_p.inicio(e),
            },
            Event::Empty(ref e) => match e.name() {
                QName(b"w:tblStyle") if en_tbl_pr => {
                    if let Some(v) = atributo(e, b"w:val") {
                        if let Some(t) = tabla.as_mut() {
                            t.estilo = Some(v);
                        }
                    }
                }
                QName(b"w:gridCol") if en_tbl_grid => {
                    if let Some(v) = atributo(e, b"w:w") {
                        if let Ok(t) = v.parse::<f32>() {
                            if let Some(tb) = tabla.as_mut() {
                                tb.grid.push(t / 20.0 * 25.4 / 72.0);
                            }
                        }
                    }
                }
                QName(b"w:tblHeader") if en_tr_pr => {
                    if let Some(t) = tabla.as_mut() {
                        t.fila_encabezado =
                            crate::estilos::valor_booleano(e, true);
                    }
                }
                QName(b"w:gridSpan") if en_tc_pr => {
                    if let Some(v) = atributo(e, b"w:val") {
                        if let Ok(n) = v.parse::<u32>() {
                            if let Some(t) = tabla.as_mut() {
                                t.celda_span = n.max(1);
                            }
                        }
                    }
                }
                QName(b"w:shd") if en_tc_pr => {
                    if let Some(v) = atributo(e, b"w:fill") {
                        if v.len() == 6 && v.chars().all(|c| c.is_ascii_hexdigit()) {
                            if let Some(t) = tabla.as_mut() {
                                t.celda_shd = Some(v);
                            }
                        }
                    }
                }
                QName(b"w:headerReference") if en_sect_pr => {
                    let tipo = atributo(e, b"w:type").unwrap_or_default();
                    if tipo.is_empty() || tipo == "default" {
                        header_ref = atributo(e, b"r:id");
                    }
                }
                QName(b"w:footerReference") if en_sect_pr => {
                    let tipo = atributo(e, b"w:type").unwrap_or_default();
                    if tipo.is_empty() || tipo == "default" {
                        footer_ref = atributo(e, b"r:id");
                    }
                }
                QName(b"w:pgSz") => {
                    if let Some(v) = atributo(e, b"w:w") {
                        if let Ok(t) = v.parse::<f32>() {
                            documento.pagina.ancho_mm = t / 20.0 * 25.4 / 72.0;
                        }
                    }
                    if let Some(v) = atributo(e, b"w:h") {
                        if let Ok(t) = v.parse::<f32>() {
                            documento.pagina.alto_mm = t / 20.0 * 25.4 / 72.0;
                        }
                    }
                }
                QName(b"w:pgMar") => {
                    let p = &mut documento.pagina;
                    if let Some(v) = atributo(e, b"w:top") {
                        if let Ok(t) = v.parse::<f32>() {
                            p.margen_superior_mm = t / 20.0 * 25.4 / 72.0;
                        }
                    }
                    if let Some(v) = atributo(e, b"w:bottom") {
                        if let Ok(t) = v.parse::<f32>() {
                            p.margen_inferior_mm = t / 20.0 * 25.4 / 72.0;
                        }
                    }
                    if let Some(v) = atributo(e, b"w:left") {
                        if let Ok(t) = v.parse::<f32>() {
                            p.margen_izquierdo_mm = t / 20.0 * 25.4 / 72.0;
                        }
                    }
                    if let Some(v) = atributo(e, b"w:right") {
                        if let Ok(t) = v.parse::<f32>() {
                            p.margen_derecho_mm = t / 20.0 * 25.4 / 72.0;
                        }
                    }
                    if let Some(v) = atributo(e, b"w:header") {
                        if let Ok(t) = v.parse::<f32>() {
                            documento.dist_encabezado_mm = t / 20.0 * 25.4 / 72.0;
                        }
                    }
                    if let Some(v) = atributo(e, b"w:footer") {
                        if let Ok(t) = v.parse::<f32>() {
                            documento.dist_pie_mm = t / 20.0 * 25.4 / 72.0;
                        }
                    }
                }
                QName(b"w:top")
                | QName(b"w:left")
                | QName(b"w:bottom")
                | QName(b"w:right")
                | QName(b"w:insideH")
                | QName(b"w:insideV") => {
                    if en_tbl_bordes {
                        let borde = leer_borde(e);
                        if let Some(t) = tabla.as_mut() {
                            match e.name().as_ref() {
                                b"w:top" => t.bordes.superior = Some(borde),
                                b"w:bottom" => t.bordes.inferior = Some(borde),
                                b"w:left" => t.bordes.izquierdo = Some(borde),
                                b"w:right" => t.bordes.derecho = Some(borde),
                                b"w:insideH" => t.bordes.dentro_h = Some(borde),
                                b"w:insideV" => t.bordes.dentro_v = Some(borde),
                                _ => {}
                            }
                        }
                    } else if en_tc_bordes {
                        let borde = leer_borde(e);
                        if let Some(t) = tabla.as_mut() {
                            match e.name().as_ref() {
                                b"w:top" => t.celda_bordes.superior = Some(borde),
                                b"w:bottom" => t.celda_bordes.inferior = Some(borde),
                                b"w:left" => t.celda_bordes.izquierdo = Some(borde),
                                b"w:right" => t.celda_bordes.derecho = Some(borde),
                                b"w:insideH" => t.celda_bordes.dentro_h = Some(borde),
                                b"w:insideV" => t.celda_bordes.dentro_v = Some(borde),
                                _ => {}
                            }
                        }
                    } else if en_tbl_cell_mar {
                        if let Some(v) = atributo(e, b"w:w") {
                            if let Ok(tw) = v.parse::<f32>() {
                                let mm = tw / 20.0 * 25.4 / 72.0;
                                let idx = match e.name().as_ref() {
                                    b"w:top" => Some(0),
                                    b"w:right" => Some(1),
                                    b"w:bottom" => Some(2),
                                    b"w:left" => Some(3),
                                    _ => None,
                                };
                                if let (Some(i), Some(t)) = (idx, tabla.as_mut()) {
                                    t.margenes[i] = Some(mm);
                                }
                            }
                        }
                    } else {
                        lector_p.vacio(e);
                    }
                }
                _ => lector_p.vacio(e),
            },
            Event::Text(ref e) => {
                lector_p.texto(&e.unescape()?);
            }
            Event::End(ref e) => match e.name() {
                QName(b"w:tblPr") => en_tbl_pr = false,
                QName(b"w:tblBorders") => en_tbl_bordes = false,
                QName(b"w:tblCellMar") => en_tbl_cell_mar = false,
                QName(b"w:tblGrid") => en_tbl_grid = false,
                QName(b"w:trPr") => en_tr_pr = false,
                QName(b"w:tcPr") => en_tc_pr = false,
                QName(b"w:tcBorders") => en_tc_bordes = false,
                QName(b"w:sectPr") => en_sect_pr = false,
                QName(b"w:tr") if en_tabla(&tabla) && profundidad_tabla == 1 => {
                    if let Some(t) = tabla.as_mut() {
                        let celdas = std::mem::take(&mut t.fila_celdas);
                        let es_encabezado = t.fila_encabezado;
                        t.filas.push(FilaTabla {
                            celdas,
                            es_encabezado,
                        });
                    }
                }
                QName(b"w:tc") if en_celda && profundidad_tabla == 1 => {
                    en_celda = false;
                    if let Some(t) = tabla.as_mut() {
                        let parrafos = std::mem::take(&mut t.celda_parrafos);
                        let celda = CeldaTabla {
                            parrafos,
                            grid_span: t.celda_span,
                            sombreado: t.celda_shd.take(),
                            bordes: std::mem::take(&mut t.celda_bordes),
                        };
                        t.fila_celdas.push(celda);
                    }
                }
                QName(b"w:tbl") => {
                    if profundidad_tabla > 0 {
                        profundidad_tabla -= 1;
                    }
                    if profundidad_tabla == 0 {
                        if let Some(mut c) = tabla.take() {
                            // Bordes: el estilo (con su basedOn) y
                            // encima los directos de la tabla.
                            let mut bordes = BordesTabla::default();
                            let mut margenes: [Option<f32>; 4] =
                                [None, None, None, None];
                            if let Some(id) = &c.estilo {
                                if estilos.existe(id) {
                                    let (b, m) = estilos.formato_tabla(id);
                                    bordes = b;
                                    margenes = m;
                                } else {
                                    documento.avisos.push(format!(
                                        "estilo de tabla '{}' no encontrado, sin bordes",
                                        id
                                    ));
                                }
                            }
                            bordes = bordes.combinar(&c.bordes);
                            for i in 0..4 {
                                if margenes[i].is_none() {
                                    margenes[i] = c.margenes[i];
                                }
                            }
                            // Márgenes por defecto de Word: 0, 108,
                            // 0, 108 twips (1.905 mm a los lados).
                            let defecto = [0.0, 108.0 / 20.0 * 25.4 / 72.0, 0.0, 108.0 / 20.0 * 25.4 / 72.0];
                            let margen_celda_mm = [
                                margenes[0].unwrap_or(defecto[0]),
                                margenes[1].unwrap_or(defecto[1]),
                                margenes[2].unwrap_or(defecto[2]),
                                margenes[3].unwrap_or(defecto[3]),
                            ];
                            documento.bloques.push(Bloque::Tabla(Tabla {
                                filas: std::mem::take(&mut c.filas),
                                anchos_columna_mm: std::mem::take(&mut c.grid),
                                bordes,
                                margen_celda_mm,
                            }));
                        }
                    }
                }
                _ => {
                    if let Some(mut term) = lector_p.fin(e.name().as_ref()) {
                        if en_celda {
                            // Párrafo dentro de una celda: sin
                            // espaciado contextual entre celdas.
                            if !term.imagenes.is_empty() {
                                documento.avisos.push(
                                    "imagen dentro de una celda de tabla, no se convierte"
                                        .to_string(),
                                );
                            }
                            if !term.formas.is_empty() && !aviso_forma_celda {
                                aviso_forma_celda = true;
                                documento.avisos.push(
                                    "forma dentro de una celda de tabla, no se convierte"
                                        .to_string(),
                                );
                            }
                            if term.parrafo.corridas.iter().any(|c| c.nota_pie.is_some())
                                && !aviso_nota_celda
                            {
                                aviso_nota_celda = true;
                                documento.avisos.push(
                                    "nota al pie dentro de una celda de tabla: solo sale el número, sin el texto de la nota"
                                        .to_string(),
                                );
                            }
                            if let Some(t) = tabla.as_mut() {
                                t.celda_parrafos.push(term.parrafo);
                            }
                        } else {
                            // Espaciado contextual entre párrafos
                            // seguidos del mismo estilo (cuerpo).
                            if term.contextual
                                && ultimo_estilo.is_some()
                                && ultimo_estilo == term.estilo
                            {
                                term.parrafo.espacio_antes_pt = 0.0;
                                if ultimo_contextual {
                                    if let Some(Bloque::Parrafo(anterior)) =
                                        documento.bloques.last_mut()
                                    {
                                        anterior.espacio_despues_pt = 0.0;
                                    }
                                }
                            }
                            ultimo_estilo = term.estilo.clone();
                            ultimo_contextual = term.contextual;
                            let solo_dibujo = term.parrafo.corridas.is_empty()
                                && (!term.imagenes.is_empty() || !term.formas.is_empty());
                            if !solo_dibujo {
                                documento
                                    .bloques
                                    .push(Bloque::Parrafo(term.parrafo));
                            }
                            for forma in term.formas {
                                documento.bloques.push(Bloque::Forma(forma));
                            }
                            for img in term.imagenes {
                                documento.bloques.push(Bloque::Imagen(img));
                            }
                        }
                    }
                }
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }

    documento.avisos.extend(lector_p.avisos.drain(..));

    // Notas al pie (word/footnotes.xml), con los números que se
    // muestran según el orden de aparición en el cuerpo.
    if let Ok(mut archivo) = zip.by_name("word/footnotes.xml") {
        let mut xml = Vec::new();
        archivo.read_to_end(&mut xml)?;
        drop(archivo);
        let (notas, mut avisos_notas) = leer_notas_pie(
            &xml,
            &estilos,
            &numeracion,
            &medios,
            &lector_p.mapa_notas,
        );
        documento.notas_pie = notas;
        documento.avisos.append(&mut avisos_notas);
    }

    // Encabezado y pie de la sección (tipo default).
    if let Some(rid) = header_ref {
        if let Some((_, destino)) = rels.get(&rid) {
            let nombre = resolver_parte(destino);
            if let Ok(mut archivo) = zip.by_name(&nombre) {
                let mut xml = Vec::new();
                archivo.read_to_end(&mut xml)?;
                drop(archivo);
                let mut lector_h = LectorParrafos::new(&estilos, &numeracion, &medios);
                documento.encabezado = lector_h.leer_fragmento(&xml)?;
                documento.avisos.extend(lector_h.avisos.drain(..));
            }
        }
    }
    if let Some(rid) = footer_ref {
        if let Some((_, destino)) = rels.get(&rid) {
            let nombre = resolver_parte(destino);
            if let Ok(mut archivo) = zip.by_name(&nombre) {
                let mut xml = Vec::new();
                archivo.read_to_end(&mut xml)?;
                drop(archivo);
                let mut lector_f = LectorParrafos::new(&estilos, &numeracion, &medios);
                documento.pie = lector_f.leer_fragmento(&xml)?;
                documento.avisos.extend(lector_f.avisos.drain(..));
            }
        }
    }

    Ok(documento)
}
