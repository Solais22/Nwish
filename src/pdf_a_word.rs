//! Conversión de PDF a Word: leer PDF -> reconstruir estructura -> .docx.
//! Devuelve también un reporte de lo que se convirtió y lo que se degradó.

use crate::docx_salida::{
    escribir_docx, fuente_principal, tiene_portada, tomar_caracteres_saneados,
    tomar_imagenes_huerfanas,
};
use crate::pdf_entrada::{ConteosArtefacto, atrapar_panico, nombre_formato};
use crate::config::{Config, ModoSalida};
use crate::documento_logico::{DocumentoSalida, ReporteReconstruccion};
use crate::reconstruccion::{reconstruir, tomar_rechazos_columnas};
use crate::registro_logs::{log_aviso, log_error, log_info, CodigoError, ErrorNwish};
use std::error::Error;
use std::path::Path;

/// Reporte de la conversión PDF -> Word.
#[derive(Debug, Default)]
pub struct ReporteConversion {
    pub paginas: usize,
    pub parrafos: usize,
    pub titulos: usize,
    /// Títulos con regla horizontal larga justo debajo (v0.37):
    /// llevan borde inferior (w:pBdr) en el Word.
    pub bordes_titulo: usize,
    pub tablas: usize,
    pub filas_tabla: usize,
    pub regiones_degradadas: usize,
    /// Regiones de texto corrido a dos columnas emitidas como párrafos
    /// en vez de como tabla (v0.20).
    pub columnas_texto: usize,
    /// Regiones candidatas a tabla que texto_en_columnas rechazó, por
    /// motivo (v0.22, diagnóstico): [pocas líneas, más de 3 racimos,
    /// sin 2 columnas principales, pocos pares, ratio bajo, columna
    /// principal baja].
    pub rechazos_columnas: [usize; 6],
    pub paginas_solo_imagen: usize,
    /// Páginas sin texto seleccionable pero con al menos una imagen
    /// (parecen escaneadas): el texto no es editable.
    pub paginas_escaneadas: usize,
    pub paginas_con_imagen: usize,
    pub imagenes: usize,
    pub imagenes_fallidas: Vec<String>,
    pub hipervinculos: usize,
    pub listas: usize,
    pub notas_pie: usize,
    pub celdas_combinadas: usize,
    pub texto_rotado: usize,
    pub columnas: usize,
    pub glifos_sin_decodificar: usize,
    pub avisos: Vec<String>,
    /// Interlineado medido en las celdas de tabla (múltiplo del sencillo).
    pub interlineado_celdas: f32,
    /// Paso entre baselines del cuerpo, como razón del tamaño de fuente.
    pub paso_cuerpo: f32,
    /// Espacio después de párrafo medido en el cuerpo, en puntos.
    pub despues_cuerpo_pt: f32,
    /// Saltos de página explícitos detectados en el PDF.
    pub saltos_pagina: usize,
    /// Páginas pliego (dobles) partidas en dos páginas verticales (v0.32).
    pub pliegos_partidos: usize,
    /// Páginas con imposición partidas en sus dos paneles (v0.33).
    pub imposiciones_partidas: usize,
    /// Fragmentos de texto del lomo descartados al partir una
    /// imposición (v0.33).
    pub texto_lomo_descartado: usize,
    /// Fuente principal del documento (la del PDF original).
    pub fuente_principal: String,
    /// Formatos de hoja del PDF, en orden, con su número de páginas:
    /// "Letter vertical × 4 páginas", "A4 horizontal × 2 páginas".
    pub formatos_hoja: Vec<String>,
    /// Imágenes de fondo distintas que quedaron en el encabezado.
    pub imagenes_fondo: usize,
    /// Imágenes a sangre con texto encima que aparecen una sola vez y
    /// van en el cuerpo, ancladas detrás del texto en su página
    /// (v0.42, punto 9): no son membrete y no van al encabezado.
    pub imagenes_fondo_pagina: usize,
    /// Partes de media del paquete que ningún dibujo referencia
    /// (auditoría v0.42, punto 9): si no está vacío, esas imágenes
    /// están en el .docx pero no se ven. También va como aviso.
    pub imagenes_huerfanas: Vec<String>,
    /// Páginas con fondo de color sólido (rectángulo de color de
    /// página completa, escrito como imagen de fondo 1×1).
    pub paginas_fondo_color: usize,
    /// Color de fondo sólido de cada página con fondo de color, en
    /// hexadecimal RRGGBB y en orden de página.
    pub colores_fondo: Vec<String>,
    /// Imágenes que no se pudieron clasificar con seguridad (en línea).
    pub imagenes_dudosas: usize,
    /// Imágenes de ancho completo entre columnas (v0.16): su centro
    /// caía fuera de las columnas y se conservaron como bloque propio
    /// en su posición (antes se perdían en silencio).
    pub imagenes_ancho_completo: usize,
    /// Páginas con /Rotate 90 o 270 (el texto puede leerse en otro orden).
    pub paginas_rotadas: usize,
    /// Fuentes del PDF reescritas a su gemela métrica:
    /// (familia del PDF, familia escrita).
    pub fuentes_mapeadas: Vec<(String, String)>,
    /// Dibujos de vectores rasterizados a PNG (v0.9).
    pub dibujos_rasterizados: usize,
    /// Dibujos rasterizados casi vacíos descartados (v0.21).
    pub dibujos_vacios_descartados: usize,
    /// Rectángulos blancos en línea descartados (v0.21).
    pub formas_blancas_descartadas: usize,
    /// Párrafos, celdas o cuadros cuyo texto claro se oscureció por
    /// no tener fondo (v0.21).
    pub texto_claro_oscurecido: usize,
    /// Figuras recogidas en su columna lateral (v0.31): el rectángulo
    /// de color de la columna se suprimió y la figura y la leyenda
    /// quedaron estrechadas a su ancho con el mismo fondo.
    pub figuras_en_columna: usize,
    /// Figuras unidas a su pie con keepNext (v0.37).
    pub figuras_unidas_pie: usize,
    /// Figuras ancladas en su posición medida, junto a su texto
    /// lateral (v0.40, ítem 2).
    pub figuras_ancladas: usize,
    /// Fondos anclados a párrafo re-anclados a su pie de figura
    /// (v0.47, WA; v0.48, W2: el log lo imprime).
    pub fondos_reanclados_a_pie: usize,
    /// Pies de figura anclados como cuadro de texto en su posición
    /// medida (v0.40, ítem 2).
    pub pies_anclados: usize,
    /// Pies de figura partidos que se unieron en un solo párrafo (v0.39).
    pub pies_unidos: usize,
    /// Fragmentos de símbolos fusionados con el párrafo vecino (v0.43).
    pub fragmentos_fusionados: usize,
    /// Formas nativas de Word (v0.10, regla híbrida): dibujos de
    /// vectores que eran figuras simples (línea, rectángulo,
    /// triángulo, elipse) y se escribieron como DrawingML editable
    /// en vez de rasterizarse. Desglose por tipo.
    pub formas_nativas: usize,
    pub formas_lineas: usize,
    pub formas_rectangulos: usize,
    pub formas_triangulos: usize,
    pub formas_elipses: usize,
    /// (v0.66, R44) Formas libres custGeom (polilíneas/curvas).
    pub formas_libres: usize,
    /// Fragmentos de texto invisible descartados (Tr 3-7, v0.11).
    pub texto_invisible: usize,
    /// Páginas que solo traían texto invisible (v0.11).
    pub paginas_solo_invisible: Vec<u32>,
    /// Superíndices y subíndices escritos (v0.11).
    pub superindices: usize,
    pub subindices: usize,
    /// Comentarios de anotaciones convertidos (v0.11).
    pub comentarios: usize,
    /// Resaltados de anotaciones convertidos (v0.11).
    pub resaltados: usize,
    /// Cuadros de texto escritos (v0.11).
    pub cuadros_texto: usize,
    /// El pie trae número de página y se escribió como campo PAGE
    /// (v0.11).
    pub pie_numero: bool,
    /// Líneas de encabezado/pie repetido llevadas a una única parte
    /// header/footer (v0.56, P0): 0 = no se detectó ningún bloque.
    pub encabezado_repetido: usize,
    pub pie_repetido: usize,
    /// Anotaciones sin equivalente en Word (v0.11).
    pub anotaciones_sin_equivalente: usize,
    /// Caracteres de control saneados al escribir el XML (v0.11, bug
    /// crítico): códigos de glifo ilegales en XML 1.0 que se mapearon a
    /// su carácter real (ligaduras, griegas, símbolos) o se eliminaron.
    pub caracteres_saneados: usize,
    /// Estructura etiquetada (v0.14, Paquete B): el PDF trae árbol de
    /// estructura y se usó para el orden de lectura, los niveles de
    /// título, las descripciones de imagen y el idioma.
    pub etiquetado: bool,
    /// Elementos de estructura registrados (MCID + OBJR).
    pub elementos_estructura: usize,
    /// Páginas cuyo orden de lectura vino del árbol de estructura.
    pub paginas_orden_estructura: usize,
    /// Títulos cuyo nivel lo asignó el rol del árbol (H1/H2/H3).
    pub titulos_rol_h1: usize,
    pub titulos_rol_h2: usize,
    pub titulos_rol_h3: usize,
    /// Imágenes con texto alternativo (/Alt) escrito en el .docx.
    pub imagenes_con_descripcion: usize,
    /// Sombreados Gouraud/Coons y patrones de mosaico aproximados con
    /// su color dominante (v0.17, Paquete D).
    pub sombreados_aproximados: usize,
    /// Usos de un modo de fusión distinto de Normal (BM, v0.17).
    pub modos_fusion: usize,
    /// Usos de una máscara de suavizado (SMask, v0.17).
    pub mascaras_suavizado: usize,
    /// Tamaños de fuente usados como reserva para un Tf sin tamaño
    /// válido (v0.30): cada uso se avisa en el reporte.
    pub tamano_fuente_reserva: Vec<f32>,
    /// Título del PDF en las propiedades del documento (v0.17).
    pub metadatos_titulo: String,
    /// Autor del PDF en las propiedades del documento (v0.17).
    pub metadatos_autor: String,
    /// Idioma del documento (/Lang), ya normalizado para Word.
    pub idioma: String,
    /// Páginas giradas (/Rotate 90/270) cuyo orden de lectura vino del
    /// árbol de estructura (no del aviso aproximado).
    pub paginas_rotadas_con_estructura: usize,
    /// Enlaces internos (/GoTo) distintos convertidos a hipervínculos
    /// con ancla (v0.15, Paquete C).
    pub enlaces_internos: usize,
    /// Marcadores internos emitidos ("dest_N", v0.15, Paquete C).
    pub marcadores: usize,
    /// Entradas del índice de marcadores del PDF heredadas como
    /// navegación (v0.75, R72).
    pub indice_marcadores: usize,
    /// Dibujos de vectores agrupados en racimos densos (v0.15).
    pub dibujos_agrupados: usize,
    /// Racimos densos de dibujos formados (v0.15).
    pub racimos_dibujos: usize,
    /// Etiquetas de página (/PageLabels, v0.15): un rango por entrada
    /// (v0.18, con estilo e inicio para el pgNumType).
    pub etiquetas_pagina: Vec<crate::pdf_entrada::RangoEtiqueta>,
    /// Folios impresos medidos (v0.42): nº de páginas del PDF con
    /// folio impreso leído del pie.
    pub folios_medidos: usize,
    /// Desfase modal folio − página del PDF (v0.42): 0 = sin folios
    /// medidos o sin desfase; distinto de 0 = el campo PAGE muestra
    /// el folio del libro (pgNumType) en vez del nº de página.
    pub folios_desfase: i32,
    /// El PDF trae JavaScript (v0.18): el código no se convierte y
    /// nunca se ejecuta; solo se avisa en el reporte.
    pub tiene_javascript: bool,
    /// Campos de formulario AcroForm convertidos a controles de
    /// contenido (w:sdt) con su valor (v0.15, Paquete C).
    pub campos_formulario: usize,
    /// Campos de texto/combo/lista sin valor (vacíos): no dejan
    /// fragmento, solo se listan.
    pub campos_formulario_vacios: usize,
    /// Botones de acción (Enviar...) sin valor convertible.
    pub campos_formulario_botones: usize,
    /// Detalle de los campos (nombre: valor), capado en el reporte.
    pub campos_formulario_detalle: Vec<String>,
    /// Capas de contenido opcional (OCG) del PDF: (nombre, visible).
    /// Solo se rellena si el PDF trae /OCProperties (v0.15, Paquete C).
    pub capas: Vec<(String, bool)>,
    /// Archivos adjuntos del PDF: (nombre, tamaño en bytes)
    /// (v0.15, Paquete C).
    pub adjuntos: Vec<(String, usize)>,
    /// Datos de los adjuntos para extraerlos a disco (nombre, bytes);
    /// no se imprime en el reporte, solo se usa en la ruta de archivo.
    pub adjuntos_datos: Vec<(String, Vec<u8>)>,
    /// Adjuntos escritos en disco junto al .docx (v0.15).
    pub adjuntos_extraidos: usize,
    /// Carpeta donde se escribieron los adjuntos (si se extrajeron).
    pub adjuntos_carpeta: String,
    /// Fragmentos e imágenes descartados por estar en capas ocultas.
    pub contenido_oculto: usize,
    /// Artefactos del PDF (v0.87, R135): encabezado/pie declarados
    /// conservados y texto de artefacto descartado por clase,
    /// contado y declarado en el reporte.
    pub artefactos: ConteosArtefacto,
    /// El PDF está cifrado (v0.15, Paquete C).
    pub cifrado: bool,
    /// Diagnóstico de la conversión (v0.34): código del fallo cuando
    /// el PDF no se pudo convertir del todo (contenido
    /// insuficiente...). None = sin diagnóstico. (v0.89, R137: el
    /// cifrado sin clave válida ya no llega al reporte: es error
    /// E006 antes de convertir, sin Word vacío.)
    pub diagnostico_codigo: Option<CodigoError>,
    /// Detalle en español del diagnóstico (qué pasó).
    pub diagnostico_detalle: String,
    /// El PDF se abrió gracias a la reparación completa de
    /// xref/trailer + /Length (v0.16): la tabla de referencias estaba
    /// dañada y se reconstruyó para poder leerlo.
    pub reparado_xref: bool,
    /// Objetos recuperados por la reparación completa de xref (v0.16).
    pub objetos_recuperados: usize,
    /// Doble pasada de verificación (v0.13): conteos del .docx releído
    /// contra el PDF original. 0 en palabras_pdf = no se pudo verificar
    /// (el ZIP no se leyó); el resto se rellena siempre que el .docx
    /// se escribió.
    pub palabras_pdf: usize,
    pub palabras_docx: usize,
    /// Densidad de espacios de la verificación (D3, v0.52): espacios
    /// por cada 100 caracteres, en el PDF (líneas reconstruidas) y en
    /// el Word (w:t releído). Se imprime en la línea de verificación.
    pub densidad_espacios_pdf: f32,
    pub densidad_espacios_docx: f32,
    pub tablas_docx: usize,
    /// Verificación visual por página (v0.35): similitud media
    /// (0..100) entre el .docx escrito y el PDF original, página por
    /// página (palabras, colores dominantes, imágenes), y las peores
    /// páginas (puntuación < 85) con su desglose.
    pub visual_media: f32,
    /// (v0.84, R123) La similitud es global (segmentos
    /// insuficientes para puntuar por página).
    pub visual_global: bool,
    pub visual_segmentos: usize,
    pub visual_peor_paginas: Vec<crate::verificacion_visual::PaginaVisual>,
    /// Denominador independiente (v0.91, R140): páginas que el
    /// árbol del PDF declara, páginas perdidas según el censo
    /// del original y operadores de texto/imagen contados en los
    /// flujos crudos. La similitud se topa con este denominador.
    pub censo_paginas_declaradas: usize,
    pub censo_paginas_perdidas: Vec<u32>,
    pub censo_operaciones_texto: usize,
    pub censo_operaciones_imagen: usize,
    pub censo_eof_presente: bool,
    /// Verificación contra el renderizado (v0.74, R63): métrica de
    /// desviaciones visibles si se activó (`--verificar-render`) y
    /// el renderizador de prueba respondió; None si no se ejecutó
    /// o no se pudo medir (el motivo va en `render_error`).
    pub render_metrica: Option<crate::verificacion_render::MetricaRender>,
    /// Motivo por el que la métrica renderizada no se midió pese a
    /// pedirse (sin renderizador, fallo al renderizar...).
    pub render_error: Option<String>,
    pub medios_docx: usize,
    pub medios_esperados: usize,
    /// VERA (v0.41): elementos ajustados contra la
    /// geometría del PDF (anclas, sangrías de párrafo y de tabla,
    /// colores de forma) antes de entregar el .docx.
    pub comparador_ajustados: usize,
    /// Resumen de una línea de VERA (v0.41).
    pub comparador_resumen: String,
    /// Modo de salida de la conversión (v0.43): Fiel al PDF o
    /// Editable limpio. Se imprime en la cabecera del reporte.
    pub modo: ModoSalida,
    /// Simplificaciones del modo limpio (v0.43): contadores del
    /// pase `normalizar_modo_limpio`; todos en 0 en modo fiel.
    pub anclas_a_linea: usize,
    pub columnas_eliminadas: usize,
    pub espaciadores_eliminados: usize,
    pub capitulares_eliminadas: usize,
    pub bandas_eliminadas: usize,
    pub cuadros_desenvueltos: usize,
    pub fondos_pagina_a_linea: usize,
    pub saltos_eliminados: usize,
}

impl ReporteConversion {
    pub fn como_texto(&self) -> String {
        let mut s = String::new();
        s.push_str(&format!(
            "REPORTE DE CONVERSIÓN PDF -> WORD (Nwish, v{})\n",
            env!("CARGO_PKG_VERSION")
        ));
        s.push_str(&format!(
            "Modo: {}\n",
            match self.modo {
                ModoSalida::Fiel => "Fiel al PDF",
                ModoSalida::Limpio => "Editable limpio",
            }
        ));
        s.push_str(&format!("Páginas del PDF: {}\n", self.paginas));
        if self.cifrado {
            s.push_str("PDF cifrado: sí (se abrió con contraseña)\n");
        }
        // Reparación de la tabla de referencias (v0.16).
        if self.reparado_xref {
            s.push_str(&format!(
                "Tabla de referencias (xref) reparada: el PDF traía la tabla dañada y se reconstruyó ({} objetos recuperados) para poder leerlo\n",
                self.objetos_recuperados
            ));
        }
        // Formularios AcroForm (v0.15, Paquete C).
        if self.campos_formulario > 0
            || self.campos_formulario_vacios > 0
            || self.campos_formulario_botones > 0
        {
            s.push_str(&format!(
                "Campos de formulario (AcroForm): {} con valor (controles de contenido), {} vacíos, {} botones sin valor\n",
                self.campos_formulario,
                self.campos_formulario_vacios,
                self.campos_formulario_botones
            ));
            for d in self.campos_formulario_detalle.iter().take(20) {
                s.push_str(&format!("  - {}\n", d));
            }
            let resto = self.campos_formulario_detalle.len().saturating_sub(20);
            if resto > 0 {
                s.push_str(&format!("  - ... y {} más\n", resto));
            }
        }
        // Capas OCG (v0.15, Paquete C).
        if !self.capas.is_empty() {
            let ocultas = self.capas.iter().filter(|(_, v)| !v).count();
            s.push_str(&format!(
                "Capas (OCG): {} en total, {} ocultas (su contenido no se extrajo)\n",
                self.capas.len(),
                ocultas
            ));
            for (nombre, visible) in &self.capas {
                if !visible {
                    s.push_str(&format!("  - Capa oculta: {}\n", nombre));
                }
            }
            if self.contenido_oculto > 0 {
                s.push_str(&format!(
                    "  - Contenido descartado por estar en capas ocultas: {} fragmento(s)/imagen(es)\n",
                    self.contenido_oculto
                ));
            }
        }
        // Adjuntos (v0.15, Paquete C).
        if !self.adjuntos.is_empty() {
            s.push_str(&format!(
                "Adjuntos (EmbeddedFiles): {} archivo(s) incrustado(s) en el PDF\n",
                self.adjuntos.len()
            ));
            for (nombre, tamano) in &self.adjuntos {
                s.push_str(&format!("  - {} ({} B)\n", nombre, tamano));
            }
            if self.adjuntos_extraidos > 0 {
                s.push_str(&format!(
                    "  - Extraídos junto al Word en la carpeta \"{}\" ({} de {})\n",
                    self.adjuntos_carpeta,
                    self.adjuntos_extraidos,
                    self.adjuntos.len()
                ));
            }
        }
        if !self.formatos_hoja.is_empty() {
            s.push_str("Formato de hoja:\n");
            for f in &self.formatos_hoja {
                s.push_str(&format!("  - {}\n", f));
            }
        }
        if self.paginas_rotadas > 0 {
            s.push_str(&format!(
                "Páginas giradas (/Rotate 90/270): {}\n",
                self.paginas_rotadas
            ));
        }
        // Estructura etiquetada (v0.14, Paquete B).
        if self.etiquetado {
            s.push_str(&format!(
                "PDF etiquetado: sí ({} elementos de estructura; idioma: {})\n",
                self.elementos_estructura, self.idioma
            ));
            if self.paginas_orden_estructura > 0 {
                s.push_str(&format!(
                    "Orden de lectura por estructura: {} de {} páginas\n",
                    self.paginas_orden_estructura, self.paginas
                ));
            }
            let por_rol = self.titulos_rol_h1 + self.titulos_rol_h2 + self.titulos_rol_h3;
            if por_rol > 0 {
                s.push_str(&format!(
                    "Títulos por rol (H1/H2/H3): {}/{}/{}\n",
                    self.titulos_rol_h1, self.titulos_rol_h2, self.titulos_rol_h3
                ));
            }
            if self.imagenes_con_descripcion > 0 {
                s.push_str(&format!(
                    "Imágenes con descripción (/Alt): {}\n",
                    self.imagenes_con_descripcion
                ));
            }
        }
        // Degradados Gouraud/Coons y patrones de mosaico aproximados
        // con su color dominante (v0.17, Paquete D): no va dentro del
        // bloque de etiquetado; cualquier PDF puede traerlos.
        if self.sombreados_aproximados > 0 {
            s.push_str(&format!(
                "Degradados y patrones aproximados con su color dominante (Gouraud/Coons o mosaico): {}\n",
                self.sombreados_aproximados
            ));
        }
        if self.modos_fusion > 0 {
            s.push_str(&format!(
                "Modos de fusión distintos de Normal (BM): {} (se aproximaron como Normal)\n",
                self.modos_fusion
            ));
        }
        if self.mascaras_suavizado > 0 {
            s.push_str(&format!(
                "Máscaras de suavizado (SMask): {} (se ignoraron; el contenido se extrajo opaco)\n",
                self.mascaras_suavizado
            ));
        }
        // Tamaño de fuente ausente (v0.30): un Tf sin tamaño válido
        // no descartó el texto; se usó un tamaño de reserva del
        // contexto (último Tf válido del stream, tamaño más frecuente
        // del documento o 12 pt). El tamaño nunca es contenido.
        if !self.tamano_fuente_reserva.is_empty() {
            let mut tamanos: Vec<f32> = self.tamano_fuente_reserva.clone();
            tamanos.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            tamanos.dedup_by(|a, b| (*a - *b).abs() < 0.01);
            let lista = tamanos
                .iter()
                .map(|t| {
                    if (t - t.round()).abs() < 0.01 {
                        format!("{} pt", t.round() as i32)
                    } else {
                        format!("{:.1} pt", t)
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            s.push_str(&format!(
                "Tamaño de fuente ausente en el PDF, se usó {} del contexto (operador Tf sin tamaño válido; {} uso(s))\n",
                lista,
                self.tamano_fuente_reserva.len()
            ));
        }
        // Metadatos del PDF en las propiedades del documento (v0.17).
        if !self.metadatos_titulo.is_empty() || !self.metadatos_autor.is_empty() {
            s.push_str("Propiedades del documento (del PDF): ");
            if !self.metadatos_titulo.is_empty() {
                s.push_str(&format!("título «{}»", self.metadatos_titulo));
            }
            if !self.metadatos_autor.is_empty() {
                if !self.metadatos_titulo.is_empty() {
                    s.push_str(", ");
                }
                s.push_str(&format!("autor {}", self.metadatos_autor));
            }
            s.push('\n');
        }
        s.push_str(&format!("Párrafos: {}\n", self.parrafos));
        s.push_str(&format!("Títulos: {}\n", self.titulos));
        if self.bordes_titulo > 0 {
            s.push_str(&format!(
                "Títulos con regla inferior (borde): {}\n",
                self.bordes_titulo
            ));
        }
        s.push_str(&format!(
            "Tablas: {} ({} filas en total)\n",
            self.tablas, self.filas_tabla
        ));
        if self.imagenes > 0 {
            s.push_str(&format!("Imágenes convertidas: {}\n", self.imagenes));
        }
        if self.dibujos_rasterizados > 0 {
            s.push_str(&format!(
                "Dibujos de vectores rasterizados a imagen: {}\n",
                self.dibujos_rasterizados
            ));
        }
        if self.dibujos_vacios_descartados > 0 {
            s.push_str(&format!(
                "Dibujos casi vacíos descartados (marcas de corte): {}\n",
                self.dibujos_vacios_descartados
            ));
        }
        if self.formas_blancas_descartadas > 0 {
            s.push_str(&format!(
                "Rectángulos blancos en línea descartados: {}\n",
                self.formas_blancas_descartadas
            ));
        }
        if self.texto_claro_oscurecido > 0 {
            s.push_str(&format!(
                "Texto claro sin fondo oscurecido para que se lea: {} párrafo(s)/celda(s)\n",
                self.texto_claro_oscurecido
            ));
        }
        if self.figuras_en_columna > 0 {
            s.push_str(&format!(
                "Figuras recogidas en su columna lateral: {}\n",
                self.figuras_en_columna
            ));
        }
        if self.figuras_unidas_pie > 0 {
            s.push_str(&format!(
                "Figuras unidas a su pie (keepNext): {}\n",
                self.figuras_unidas_pie
            ));
        }
        if self.figuras_ancladas > 0 {
            s.push_str(&format!(
                "Figuras ancladas en su posición medida (lado a lado): {}\n",
                self.figuras_ancladas
            ));
        }
        if self.fondos_reanclados_a_pie > 0 {
            s.push_str(&format!(
                "Fondos re-anclados a su pie de figura: {}\n",
                self.fondos_reanclados_a_pie
            ));
        }
        if self.pies_anclados > 0 {
            s.push_str(&format!(
                "Pies de figura anclados como cuadro de texto: {}\n",
                self.pies_anclados
            ));
        }
        if self.pies_unidos > 0 {
            s.push_str(&format!(
                "Pies de figura unidos en un solo párrafo: {}\n",
                self.pies_unidos
            ));
        }
        if self.fragmentos_fusionados > 0 {
            s.push_str(&format!(
                "Fragmentos de símbolos fusionados con el párrafo vecino: {}\n",
                self.fragmentos_fusionados
            ));
        }
        if self.formas_nativas > 0 {
            s.push_str(&format!(
                "Formas nativas de Word: {} (líneas: {}, rectángulos: {}, triángulos: {}, elipses: {}, libres: {})\n",
                self.formas_nativas,
                self.formas_lineas,
                self.formas_rectangulos,
                self.formas_triangulos,
                self.formas_elipses,
                self.formas_libres
            ));
        }
        // (v0.66, R43) Métrica permanente de tipo: trazos vectoriales
        // emitidos como forma nativa editable contra rasterizados a
        // imagen. Sin esta línea, rasterizar contaba como acierto y
        // el hueco fue invisible 65 versiones.
        let trazos = self.formas_nativas + self.dibujos_rasterizados;
        if trazos > 0 {
            s.push_str(&format!(
                "Trazos vectoriales: {} nativos ({:.1}%) / {} rasterizados a imagen ({:.1}%)\n",
                self.formas_nativas,
                100.0 * self.formas_nativas as f32 / trazos as f32,
                self.dibujos_rasterizados,
                100.0 * self.dibujos_rasterizados as f32 / trazos as f32
            ));
        }
        if self.texto_invisible > 0 {
            s.push_str(&format!(
                "Texto invisible descartado (Tr 3-7): {} fragmento(s)\n",
                self.texto_invisible
            ));
        }
        // Artefactos (v0.87, R135): lo declarado encabezado/pie se
        // conservó; lo demás se descartó contado por clase. Sin
        // esta línea el descarte era silencioso y el verificador
        // daba 100% sobre el documento mutilado.
        if self.artefactos.hay_algo() {
            let a = &self.artefactos;
            if a.conservados() > 0 {
                s.push_str(&format!(
                    "Artefactos de encabezado/pie declarados conservados: {} fragmento(s) de encabezado, {} de pie\n",
                    a.conservados_encabezado, a.conservados_pie
                ));
            }
            let mut partes: Vec<String> = Vec::new();
            if a.descartados_paginacion_fragmentos > 0 {
                partes.push(format!(
                    "paginación {} fragmento(s)/{} palabra(s)",
                    a.descartados_paginacion_fragmentos,
                    a.descartados_paginacion_palabras
                ));
            }
            if a.descartados_marca_agua_fragmentos > 0 {
                partes.push(format!(
                    "marca de agua {} fragmento(s)/{} palabra(s)",
                    a.descartados_marca_agua_fragmentos,
                    a.descartados_marca_agua_palabras
                ));
            }
            if a.descartados_disposicion_fragmentos > 0 {
                partes.push(format!(
                    "disposición/decoración {} fragmento(s)/{} palabra(s)",
                    a.descartados_disposicion_fragmentos,
                    a.descartados_disposicion_palabras
                ));
            }
            if !partes.is_empty() {
                s.push_str(&format!(
                    "Texto de artefacto descartado (contado, no silencioso): {}\n",
                    partes.join("; ")
                ));
            }
        }
        if !self.paginas_solo_invisible.is_empty() {
            let lista: Vec<String> = self
                .paginas_solo_invisible
                .iter()
                .map(|n| n.to_string())
                .collect();
            s.push_str(&format!(
                "Páginas que solo traían texto invisible: {}\n",
                lista.join(", ")
            ));
        }
        if self.superindices > 0 || self.subindices > 0 {
            s.push_str(&format!(
                "Superíndices: {}; subíndices: {}\n",
                self.superindices, self.subindices
            ));
        }
        if self.comentarios > 0 {
            s.push_str(&format!(
                "Comentarios de anotaciones convertidos: {}\n",
                self.comentarios
            ));
        }
        if self.resaltados > 0 {
            s.push_str(&format!("Resaltados convertidos: {}\n", self.resaltados));
        }
        if self.cuadros_texto > 0 {
            s.push_str(&format!(
                "Cuadros de texto convertidos: {}\n",
                self.cuadros_texto
            ));
        }
        if self.pie_numero {
            s.push_str("Número de página del pie: campo PAGE\n");
        }
        if self.encabezado_repetido > 0 {
            s.push_str(&format!(
                "Encabezado repetido en parte header única: {} línea(s)\n",
                self.encabezado_repetido
            ));
        }
        if self.pie_repetido > 0 {
            s.push_str(&format!(
                "Pie repetido en parte footer única con campo PAGE: {} línea(s)\n",
                self.pie_repetido
            ));
        }
        if self.anotaciones_sin_equivalente > 0 {
            s.push_str(&format!(
                "Anotaciones sin equivalente en Word (solo aviso): {}\n",
                self.anotaciones_sin_equivalente
            ));
        }
        if self.caracteres_saneados > 0 {
            s.push_str(&format!(
                "Caracteres de control saneados (XML 1.0): {}\n",
                self.caracteres_saneados
            ));
        }
        if self.paginas_con_imagen > 0 {
            s.push_str(&format!(
                "Páginas con imagen de fondo/membrete: {}\n",
                self.paginas_con_imagen
            ));
        }
        if self.imagenes_fondo > 0 {
            s.push_str(&format!(
                "Imágenes de fondo en el encabezado: {}\n",
                self.imagenes_fondo
            ));
        }
        if self.imagenes_fondo_pagina > 0 {
            s.push_str(&format!(
                "Imágenes de fondo de una sola página (ancladas detrás del texto en su página): {}\n",
                self.imagenes_fondo_pagina
            ));
        }
        if !self.imagenes_huerfanas.is_empty() {
            s.push_str(&format!(
                "¡ATENCIÓN! Imágenes huérfanas en el paquete (están en el .docx pero ningún dibujo las usa y no se ven): {}\n",
                self.imagenes_huerfanas.join(", ")
            ));
        }
        if self.paginas_fondo_color > 0 {
            // Colores distintos con su nº de páginas (en orden de aparición).
            let mut distintos: Vec<(String, usize)> = Vec::new();
            for c in &self.colores_fondo {
                if let Some(e) = distintos.iter_mut().find(|(h, _)| h == c) {
                    e.1 += 1;
                } else {
                    distintos.push((c.clone(), 1));
                }
            }
            let lista: Vec<String> = distintos
                .iter()
                .map(|(h, n)| {
                    if *n > 1 {
                        format!("#{} (×{})", h, n)
                    } else {
                        format!("#{}", h)
                    }
                })
                .collect();
            s.push_str(&format!(
                "Fondos de color sólido: {} páginas ({})\n",
                self.paginas_fondo_color,
                lista.join(", ")
            ));
        }
        if self.imagenes_dudosas > 0 {
            s.push_str(&format!(
                "Imágenes sin clasificar (se dejaron en línea): {}\n",
                self.imagenes_dudosas
            ));
        }
        // Figuras de ancho completo entre columnas (v0.16).
        if self.imagenes_ancho_completo > 0 {
            s.push_str(&format!(
                "Imágenes de ancho completo entre columnas: {} (su centro caía fuera de las columnas; se conservaron como bloque propio en su posición)\n",
                self.imagenes_ancho_completo
            ));
        }
        if self.hipervinculos > 0 {
            s.push_str(&format!("Hipervínculos: {}\n", self.hipervinculos));
        }
        // Dibujos densos agrupados (v0.15, Paquete C).
        if self.racimos_dibujos > 0 {
            s.push_str(&format!(
                "Dibujos densos agrupados: {} trazos en {} racimo(s) (formas libres por rachas de pintura cuando el racimo cabe, R57; imagen si es denso)\n",
                self.dibujos_agrupados, self.racimos_dibujos
            ));
        }
        // Etiquetas de página (v0.15, Paquete C): se leen y se
        // reportan; su formato e inicio van al pgNumType de cada
        // sección (v0.18). El prefijo /P no tiene equivalente en Word
        // y no se escribe en la numeración.
        if !self.etiquetas_pagina.is_empty() {
            let partes: Vec<String> = self
                .etiquetas_pagina
                .iter()
                .map(|r| format!("pág. {}: \"{}\"", r.pagina, r.etiqueta))
                .collect();
            let mut linea = format!(
                "Etiquetas de página (/PageLabels): {} rango(s): {}",
                self.etiquetas_pagina.len(),
                partes.join(", ")
            );
            if self.etiquetas_pagina.iter().any(|r| !r.prefijo.is_empty()) {
                linea.push_str("; los prefijos de etiqueta no tienen equivalente en Word y no se escribieron en la numeración");
            }
            linea.push('\n');
            s.push_str(&linea);
        }
        // Folios impresos medidos (v0.42): el campo PAGE muestra el
        // folio del libro (pgNumType) cuando el PDF no trae
        // /PageLabels; sin desfase no se toca la numeración.
        if self.folios_medidos > 0 {
            if self.folios_desfase != 0 {
                s.push_str(&format!(
                    "Folios impresos medidos en {} página(s): desfase {:+}; el campo PAGE muestra el folio del libro (pgNumType) en vez del nº de página del PDF\n",
                    self.folios_medidos, self.folios_desfase
                ));
            } else {
                s.push_str(&format!(
                    "Folios impresos medidos en {} página(s): sin desfase (el folio coincide con la página)\n",
                    self.folios_medidos
                ));
            }
        }
        // Enlaces internos y marcadores (v0.15, Paquete C).
        if self.enlaces_internos > 0 || self.marcadores > 0 {
            s.push_str(&format!(
                "Enlaces internos (/GoTo): {} distintos, con {} marcador(es) de destino\n",
                self.enlaces_internos, self.marcadores
            ));
        }
        if self.indice_marcadores > 0 {
            s.push_str(&format!(
                "Índice de marcadores del PDF heredado: {} entrada(s) como marcadores de navegación del Word (sin índice visible inventado)\n",
                self.indice_marcadores
            ));
        }
        if !self.fuente_principal.is_empty() {
            s.push_str(&format!("Fuente principal: {}\n", self.fuente_principal));
        }
        if !self.fuentes_mapeadas.is_empty() {
            s.push_str("Fuentes del PDF escritas con su gemela métrica:\n");
            for (orig, gemela) in &self.fuentes_mapeadas {
                s.push_str(&format!(
                    "  - {} -> {} (el PDF trae la sustituta que el exportador usó en lugar de la fuente del documento original)\n",
                    orig, gemela
                ));
            }
        }
        if self.interlineado_celdas > 0.0 {
            s.push_str(&format!(
                "Interlineado medido en celdas de tabla: {:.2}× el sencillo\n",
                self.interlineado_celdas
            ));
        }
        if self.paso_cuerpo > 0.0 {
            s.push_str(&format!(
                "Interlineado medido en el cuerpo: {:.2}× el tamaño de fuente\n",
                self.paso_cuerpo
            ));
        }
        if self.despues_cuerpo_pt >= 0.0 {
            s.push_str(&format!(
                "Espacio después de párrafo: {:.1} pt\n",
                self.despues_cuerpo_pt
            ));
        }
        if self.saltos_pagina > 0 {
            s.push_str(&format!(
                "Saltos de página explícitos: {}\n",
                self.saltos_pagina
            ));
        }
        if self.pliegos_partidos > 0 {
            s.push_str(&format!(
                "Páginas pliego (dobles) partidas en dos páginas verticales: {}\n",
                self.pliegos_partidos
            ));
        }
        if self.imposiciones_partidas > 0 {
            s.push_str(&format!(
                "Páginas con imposición partidas en sus dos paneles: {}\n",
                self.imposiciones_partidas
            ));
        }
        if self.texto_lomo_descartado > 0 {
            s.push_str(&format!(
                "Fragmentos de texto del lomo descartados (duplicados en la portada): {}\n",
                self.texto_lomo_descartado
            ));
        }
        if self.listas > 0 {
            s.push_str(&format!("Ítems de lista: {}\n", self.listas));
        }
        if self.notas_pie > 0 {
            s.push_str(&format!("Notas al pie: {}\n", self.notas_pie));
        }
        if self.celdas_combinadas > 0 {
            s.push_str(&format!(
                "Celdas combinadas: {}\n",
                self.celdas_combinadas
            ));
        }
        if self.texto_rotado > 0 {
            s.push_str(&format!(
                "Páginas con texto girado: {}\n",
                self.texto_rotado
            ));
        }
        if self.columnas > 0 {
            s.push_str(&format!("Páginas con varias columnas: {}\n", self.columnas));
        }
        if self.regiones_degradadas > 0 {
            s.push_str(&format!(
                "Regiones de tabla degradadas a texto: {}\n",
                self.regiones_degradadas
            ));
        }
        if self.columnas_texto > 0 {
            s.push_str(&format!(
                "Texto a dos columnas emitido como párrafos (no como tabla): {} regiones\n",
                self.columnas_texto
            ));
        }
        if self.rechazos_columnas.iter().sum::<usize>() > 0 {
            s.push_str(&format!(
                "Regiones que no fueron texto en columnas (quedaron como tabla): pocas líneas {}, sin columna con flujo {}, pies {}, pocos pares {}, ratio bajo {}, columna baja {}\n",
                self.rechazos_columnas[0],
                self.rechazos_columnas[1],
                self.rechazos_columnas[2],
                self.rechazos_columnas[3],
                self.rechazos_columnas[4],
                self.rechazos_columnas[5]
            ));
        }
        if self.paginas_escaneadas > 0 {
            s.push_str(&format!(
                "Páginas solo con imagen (sin texto): {}\n",
                self.paginas_escaneadas
            ));
        }
        if self.paginas_solo_imagen > 0 {
            s.push_str(&format!(
                "Páginas vacías (sin texto ni imagen): {}\n",
                self.paginas_solo_imagen
            ));
        }
        if self.glifos_sin_decodificar > 0 {
            s.push_str(&format!(
                "Glifos sin decodificar a Unicode: {}\n",
                self.glifos_sin_decodificar
            ));
        }
        if !self.imagenes_fallidas.is_empty() {
            s.push_str("Imágenes no convertidas:\n");
            for a in &self.imagenes_fallidas {
                s.push_str(&format!("  - {}\n", a));
            }
        }
        // Doble pasada de verificación (v0.13): siempre se muestra,
        // para que se vea que la comprobación corrió; los desajustes
        // van además como avisos.
        // (v0.87, R135) El denominador incluye las palabras de
        // artefacto descartadas; se dice en la misma línea para que
        // la diferencia con el Word no parezca pérdida sin declarar.
        // (v0.91, R140) Con páginas perdidas según el censo, el
        // conteo de palabras solo cubre las legibles: se dice en
        // la misma línea, o «80 en el PDF, 80 en el Word» sobre un
        // truncado de 3 páginas parece una conversión completa.
        let nota_perdidas = if self.censo_paginas_perdidas.is_empty() {
            String::new()
        } else {
            format!(
                " (solo páginas legibles: {} página(s) declaradas sin contenido legible no entran en el conteo)",
                self.censo_paginas_perdidas.len()
            )
        };
        let nota_artefactos = if self.artefactos.descartados_palabras() > 0 {
            format!(
                " (incluye {} palabras de artefacto descartadas, declaradas arriba)",
                self.artefactos.descartados_palabras()
            )
        } else {
            String::new()
        };
        s.push_str(&format!(
            "Verificación (doble pasada): {} palabras en el PDF{}{}, {} en el Word; {} tablas en el Word; {} imágenes en el Word ({} esperadas); densidad de espacios {:.1}/100 en el PDF, {:.1}/100 en el Word\n",
            self.palabras_pdf,
            nota_artefactos,
            nota_perdidas,
            self.palabras_docx,
            self.tablas_docx,
            self.medios_docx,
            self.medios_esperados,
            self.densidad_espacios_pdf,
            self.densidad_espacios_docx
        ));
        // Denominador independiente (v0.91, R140): el censo del
        // original va en el reporte de cada conversión, para que
        // la nota se pueda contrastar contra lo declarado y no
        // solo contra lo conservado.
        if self.censo_paginas_declaradas > 0 {
            let perdidas = if self.censo_paginas_perdidas.is_empty() {
                "ninguna página perdida".to_string()
            } else {
                let lista: Vec<String> = self
                    .censo_paginas_perdidas
                    .iter()
                    .map(|n| n.to_string())
                    .collect();
                format!(
                    "{} página(s) perdida(s) (pág. {})",
                    self.censo_paginas_perdidas.len(),
                    lista.join(", ")
                )
            };
            let eof = if self.censo_eof_presente {
                ""
            } else {
                "; el archivo no trae %%EOF (puede estar truncado)"
            };
            s.push_str(&format!(
                "Denominador independiente (censo del original): {} página(s) declaradas, {}; {} operaciones de texto y {} de imagen en los flujos originales{}\n",
                self.censo_paginas_declaradas,
                perdidas,
                self.censo_operaciones_texto,
                self.censo_operaciones_imagen,
                eof
            ));
        }
        // Verificación visual por página (v0.35): similitud media y
        // las peores páginas (<85) con su desglose. Sin guiones al
        // inicio de línea a propósito: el corredor del corpus toma
        // como avisos todas las líneas con "-" tras "Avisos:" y estas
        // líneas van antes de esa sección.
        if self.visual_global {
            s.push_str(&format!(
                "Verificación visual: similitud global {:.1}% ({} páginas, {} segmento(s) en el Word: sin un segmento por página no se puntúa por página). ",
                self.visual_media, self.paginas, self.visual_segmentos
            ));
        } else {
            s.push_str(&format!(
                "Verificación visual: similitud media por página {:.1}% ({} páginas). ",
                self.visual_media, self.paginas
            ));
        }
        if self.visual_peor_paginas.is_empty() {
            s.push_str("Ninguna página por debajo de 85.\n");
        } else {
            s.push_str(&format!(
                "{} página(s) por debajo de 85:\n",
                self.visual_peor_paginas.len()
            ));
            for pv in self.visual_peor_paginas.iter().take(10) {
                if pv.perdida_independiente {
                    s.push_str(&format!(
                        "  pág. {}: 0.0% (página declarada en el original sin contenido legible: pérdida según el denominador independiente)\n",
                        pv.pagina
                    ));
                    continue;
                }
                let colores = if pv.colores_faltan.is_empty() {
                    "ninguno".to_string()
                } else {
                    pv.colores_faltan.join(", ")
                };
                s.push_str(&format!(
                    "  pág. {}: {:.1}% (palabras {}/{}, colores dominantes {} (faltan: {}), imágenes {}/{})\n",
                    pv.pagina,
                    pv.puntuacion,
                    pv.palabras_docx,
                    pv.palabras_pdf,
                    pv.colores_pdf,
                    colores,
                    pv.imagenes_docx,
                    pv.imagenes_pdf
                ));
            }
        }
        // Verificación renderizada (v0.74, R63): la métrica va en
        // el reporte de cada conversión; si no se ejecutó o no se
        // pudo medir, se declara, nunca se inventa el número.
        match (&self.render_metrica, &self.render_error) {
            (Some(m), _) => {
                s.push_str(&format!("{}\n", m.como_texto()));
                for d in m.detalle.iter().take(10) {
                    s.push_str(&format!("  pág. render: {}\n", d));
                }
            }
            (None, Some(e)) => {
                s.push_str(&format!(
                    "Verificación renderizada: no medida ({})\n",
                    e
                ));
            }
            (None, None) => {
                s.push_str(
                    "Verificación renderizada: no ejecutada (actívala con --verificar-render; renderizador de prueba WordCraft)\n",
                );
            }
        }
        // VERA (v0.41): una línea con lo ajustado contra
        // la geometría del PDF antes de entregar. Va antes del
        // diagnóstico como las demás verificaciones.
        if !self.comparador_resumen.is_empty() {
            s.push_str(&format!("{}\n", self.comparador_resumen));
        }
        // Simplificaciones del modo limpio (v0.43): solo se imprime
        // si el pase hizo algo.
        if self.anclas_a_linea
            + self.columnas_eliminadas
            + self.espaciadores_eliminados
            + self.capitulares_eliminadas
            + self.bandas_eliminadas
            + self.cuadros_desenvueltos
            + self.fondos_pagina_a_linea
            + self.saltos_eliminados
            > 0
        {
            s.push_str("Simplificaciones del modo limpio:\n");
            if self.anclas_a_linea > 0 {
                s.push_str(&format!(
                    "  - {} ancla(s) pasadas a en línea\n",
                    self.anclas_a_linea
                ));
            }
            if self.columnas_eliminadas > 0 {
                s.push_str(&format!(
                    "  - {} sección(es) de columnas eliminadas\n",
                    self.columnas_eliminadas
                ));
            }
            if self.espaciadores_eliminados > 0 {
                s.push_str(&format!(
                    "  - {} espaciador(es) medidos eliminados\n",
                    self.espaciadores_eliminados
                ));
            }
            if self.capitulares_eliminadas > 0 {
                s.push_str(&format!(
                    "  - {} capitular(es) eliminadas\n",
                    self.capitulares_eliminadas
                ));
            }
            if self.bandas_eliminadas > 0 {
                s.push_str(&format!(
                    "  - {} banda(s) de color eliminadas\n",
                    self.bandas_eliminadas
                ));
            }
            if self.cuadros_desenvueltos > 0 {
                s.push_str(&format!(
                    "  - {} cuadro(s) de texto desenvueltos en párrafos\n",
                    self.cuadros_desenvueltos
                ));
            }
            if self.fondos_pagina_a_linea > 0 {
                s.push_str(&format!(
                    "  - {} fondo(s) de página pasados a imagen en línea\n",
                    self.fondos_pagina_a_linea
                ));
            }
            if self.saltos_eliminados > 0 {
                s.push_str(&format!(
                    "  - {} salto(s) de página eliminados\n",
                    self.saltos_eliminados
                ));
            }
        }
        // Diagnóstico (v0.34): el código de lo que falló, si algo
        // falló, o la confirmación de que no hubo errores. Va ANTES
        // de la lista de avisos a propósito: el corredor del corpus
        // toma como avisos todas las líneas con "-" tras "Avisos:" y
        // la viñeta del diagnóstico se contaría como un aviso más.
        s.push_str("Diagnóstico:\n");
        match self.diagnostico_codigo {
            Some(codigo) => {
                s.push_str(&format!(
                    "  - {} — {}: {}. Qué hacer: {}\n",
                    codigo.codigo(),
                    codigo.titulo(),
                    self.diagnostico_detalle,
                    codigo.que_hacer()
                ));
            }
            None if !self.avisos.is_empty() => {
                s.push_str(&format!(
                    "  - Conversión terminada con desviaciones declaradas; {} aviso(s): revisa los avisos.\n",
                    self.avisos.len()
                ));
            }
            None => {
                s.push_str("  - Sin errores ni avisos.\n");
            }
        }
        if !self.avisos.is_empty() {
            s.push_str("Avisos:\n");
            for a in &self.avisos {
                s.push_str(&format!("  - {}\n", a));
            }
        }
        s
    }
}

/// Convierte un PDF (bytes) en un .docx (bytes) con su reporte.
/// Red de seguridad (v0.12): cualquier pánico dentro de la conversión
/// (p. ej. lopdf con un archivo dañado) se atrapa y se devuelve como
/// error limpio en vez de cerrar el proceso de golpe (rc=101).
pub fn convertir_pdf_a_word(
    bytes: &[u8],
) -> Result<(Vec<u8>, ReporteConversion), Box<dyn Error>> {
    convertir_pdf_a_word_con_contrasena(bytes, None)
}

/// Como `convertir_pdf_a_word`, con una contraseña para PDFs cifrados
/// (v0.15, Paquete C; v0.89, R137): si el PDF está cifrado se prueba
/// solo esta contraseña (usuario o propietario), o la vacía de
/// usuario si no se da ninguna; nunca se adivinan claves y sin
/// clave válida devuelve error E006 sin producir .docx.
pub fn convertir_pdf_a_word_con_contrasena(
    bytes: &[u8],
    contrasena: Option<&str>,
) -> Result<(Vec<u8>, ReporteConversion), Box<dyn Error>> {
    convertir_pdf_a_word_con_config(bytes, contrasena, Config::default())
}

/// Como `convertir_pdf_a_word_con_contrasena`, con la configuración
/// completa (v0.43): aquí entra el modo de salida (`Fiel` por defecto;
/// `Limpio` emite el documento editable).
pub fn convertir_pdf_a_word_con_config(
    bytes: &[u8],
    contrasena: Option<&str>,
    config: Config,
) -> Result<(Vec<u8>, ReporteConversion), Box<dyn Error>> {
    atrapar_panico(
        move || convertir_pdf_a_word_interno(bytes, contrasena, &config),
        "La conversión falló: el PDF está dañado o tiene una estructura que el motor no pudo procesar",
    )
}

/// Cuerpo de la conversión (ver `convertir_pdf_a_word`).
fn convertir_pdf_a_word_interno(
    bytes: &[u8],
    contrasena: Option<&str>,
    config: &Config,
) -> Result<(Vec<u8>, ReporteConversion), Box<dyn Error>> {
    // (v0.42) Una sola Config para toda la conversión: los umbrales
    // de lectura, reconstrucción, comparador y verificación salen de
    // aquí (valores por defecto = comportamiento de v0.41). En v0.43
    // la Config la trae quien llama (el modo de salida vive en ella).
    let pdf = crate::pdf_entrada::leer_pdf_con_contrasena(bytes, contrasena, config)?;
    let mut reporte = ReporteConversion {
        paginas: pdf.paginas_totales,
        cifrado: pdf.cifrado,
        reparado_xref: pdf.reparado_xref,
        objetos_recuperados: pdf.objetos_recuperados,
        // (v0.43) El modo de salida de esta conversión.
        modo: config.modo,
        censo_paginas_declaradas: pdf
            .censo
            .paginas_declaradas_arbol
            .max(pdf.paginas_totales)
            .max(pdf.paginas.len()),
        censo_operaciones_texto: pdf.censo.operaciones_texto(),
        censo_operaciones_imagen: pdf.censo.operaciones_imagen(),
        censo_eof_presente: pdf.censo.eof_presente,
        ..Default::default()
    };
    if pdf.reparado_xref {
        reporte.avisos.push(format!(
            "El PDF traía la tabla de referencias (xref) dañada y se reparó para poder leerlo ({} objetos recuperados).",
            pdf.objetos_recuperados
        ));
    }
    // Capas OCG (v0.15, Paquete C).
    reporte.capas = pdf.capas.clone();
    reporte.contenido_oculto = pdf.contenido_oculto;
    reporte.artefactos = pdf.artefactos.clone();
    // Adjuntos (v0.15, Paquete C).
    for a in &pdf.adjuntos {
        reporte.adjuntos.push((a.nombre.clone(), a.tamano));
        reporte.adjuntos_datos.push((a.nombre.clone(), a.datos.clone()));
    }
    // Campos de formulario (v0.15, Paquete C): lo que se convirtió y
    // lo que quedó vacío o sin valor.
    {
        use crate::pdf_entrada::TipoCampo;
        for campo in &pdf.campos {
            match campo.tipo {
                TipoCampo::Texto | TipoCampo::Combo | TipoCampo::Lista => {
                    if campo.valor.is_empty() {
                        reporte.campos_formulario_vacios += 1;
                        reporte.campos_formulario_detalle.push(format!(
                            "{}: (vacío)",
                            campo.nombre
                        ));
                    } else {
                        reporte.campos_formulario += 1;
                        reporte.campos_formulario_detalle.push(format!(
                            "{}: {}",
                            campo.nombre, campo.valor
                        ));
                    }
                }
                TipoCampo::Casilla => {
                    reporte.campos_formulario += 1;
                    reporte.campos_formulario_detalle.push(format!(
                        "{}: {}",
                        campo.nombre,
                        if campo.seleccionado {
                            "marcada"
                        } else {
                            "sin marcar"
                        }
                    ));
                }
                TipoCampo::Radio => {
                    reporte.campos_formulario += 1;
                    reporte.campos_formulario_detalle.push(format!(
                        "{}: {}",
                        campo.nombre,
                        if campo.seleccionado {
                            "elegida"
                        } else {
                            "no elegida"
                        }
                    ));
                }
                TipoCampo::Boton => {
                    reporte.campos_formulario_botones += 1;
                    reporte.campos_formulario_detalle.push(format!(
                        "{}: botón sin valor convertible",
                        campo.nombre
                    ));
                }
            }
        }
        if reporte.campos_formulario_vacios > 0 {
            reporte.avisos.push(format!(
                "{} campo(s) de formulario están vacíos (sin valor): no se convirtieron (el campo no sale en el Word).",
                reporte.campos_formulario_vacios
            ));
        }
        if reporte.campos_formulario_botones > 0 {
            reporte.avisos.push(format!(
                "{} botón/botones de acción del formulario no tienen valor que convertir (p. ej. Enviar).",
                reporte.campos_formulario_botones
            ));
        }
    }
    for p in &pdf.paginas {
        reporte.glifos_sin_decodificar += p.glifos_sin_decodificar;
        if p.fragmentos.is_empty() && p.texto_invisible > 0 {
            reporte.paginas_solo_invisible.push(p.numero);
        }
        if p.rotacion == 90 || p.rotacion == 270 {
            reporte.paginas_rotadas += 1;
        }
    }
    // Páginas escaneadas: sin fragmentos de texto pero con imagen.
    // Excepción: la primera página sin texto de un documento con texto
    // en el resto es la portada diseñada (imagen a sangre con el texto
    // dentro de la imagen), no un escaneo.
    {
        let con_texto = pdf
            .paginas
            .iter()
            .filter(|p| !p.fragmentos.is_empty())
            .count();
        for (i, p) in pdf.paginas.iter().enumerate() {
            if p.fragmentos.is_empty() && p.tiene_imagen {
                let es_portada = i == 0 && pdf.paginas.len() > 1 && con_texto > 0;
                if !es_portada {
                    reporte.paginas_escaneadas += 1;
                }
            }
        }
    }
    // Formatos de hoja en orden, agrupados por rachas de páginas con el
    // mismo tamaño efectivo: "Letter vertical × 4 páginas".
    {
        let mut inicio: Option<(f32, f32)> = None;
        let mut n = 0usize;
        let cerrar = |inicio: &mut Option<(f32, f32)>, n: &mut usize, out: &mut Vec<String>| {
            if let Some((a, h)) = inicio.take() {
                let nombre = nombre_formato(a, h);
                let pag = if *n == 1 { "página" } else { "páginas" };
                out.push(format!("{} × {} {}", nombre, n, pag));
                *n = 0;
            }
        };
        for p in &pdf.paginas {
            let tam = (p.ancho_efectivo(), p.alto_efectivo());
            match inicio {
                Some((a, h))
                    if (a - tam.0).abs() <= 1.0 && (h - tam.1).abs() <= 1.0 =>
                {
                    n += 1;
                }
                _ => {
                    cerrar(&mut inicio, &mut n, &mut reporte.formatos_hoja);
                    inicio = Some(tam);
                    n = 1;
                }
            }
        }
        cerrar(&mut inicio, &mut n, &mut reporte.formatos_hoja);
    }
    let (mut doc, rep_rec): (DocumentoSalida, ReporteReconstruccion) =
        reconstruir(
        &pdf.paginas,
        &pdf.destinos_paginas,
        &pdf.etiquetas_pagina,
        &pdf.indice_marcadores,
        config,
    );
    // Idioma del PDF etiquetado (v0.14): va al documento para que el
    // escritor lo ponga en styles.xml.
    doc.idioma = pdf.idioma.clone();
    // Metadatos del PDF (v0.17, Paquete D): van a las propiedades del
    // documento (core.xml) y al reporte.
    doc.metadatos = pdf.metadatos.clone();
    reporte.metadatos_titulo = pdf.metadatos.titulo.clone().unwrap_or_default();
    reporte.metadatos_autor = pdf.metadatos.autor.clone().unwrap_or_default();
    // Estructura etiquetada (v0.14, Paquete B): lo que el árbol aportó.
    reporte.etiquetado = pdf.etiquetado;
    reporte.elementos_estructura = pdf.elementos_estructura;
    reporte.imagenes_con_descripcion = pdf.imagenes_con_descripcion;
    reporte.sombreados_aproximados = pdf.sombreados_aproximados;
    reporte.modos_fusion = pdf.modos_fusion;
    reporte.mascaras_suavizado = pdf.mascaras_suavizado;
    reporte.tamano_fuente_reserva = pdf.tamano_fuente_reserva.clone();
    reporte.idioma = pdf
        .idioma
        .clone()
        .unwrap_or_else(|| "es-MX".to_string());
    reporte.paginas_orden_estructura = rep_rec.paginas_orden_estructura;
    reporte.titulos_rol_h1 = rep_rec.titulos_rol_h1;
    reporte.titulos_rol_h2 = rep_rec.titulos_rol_h2;
    reporte.titulos_rol_h3 = rep_rec.titulos_rol_h3;
    // Páginas giradas cuyo orden de lectura vino del árbol: su orden
    // ya no es aproximado y no llevan el aviso de giradas.
    reporte.paginas_rotadas_con_estructura = pdf
        .paginas
        .iter()
        .filter(|p| {
            (p.rotacion == 90 || p.rotacion == 270) && {
                let con = p
                    .fragmentos
                    .iter()
                    .filter(|f| f.orden_estructura.is_some())
                    .count();
                con > 0 && con * 2 >= p.fragmentos.len()
            }
        })
        .count();
    reporte.parrafos = rep_rec.parrafos;
    reporte.titulos = rep_rec.titulos;
    reporte.bordes_titulo = rep_rec.bordes_titulo;
    reporte.tablas = rep_rec.tablas;
    reporte.filas_tabla = rep_rec.filas_tabla;
    reporte.regiones_degradadas = rep_rec.regiones_degradadas;
    reporte.columnas_texto = rep_rec.columnas_texto;
    reporte.paginas_solo_imagen = rep_rec.paginas_solo_imagen;
    // Guardia de contenido (v0.19): si el PDF declara N páginas y la
    // extracción recupera contenido legible (texto o imagen) en menos
    // de la mitad, se avisa en grande. Antes el guardia de la
    // reparación aceptaba el archivo con solo 1 página legible de 230
    // (caso real: "Un viaje al Cosmos", donde /Contents era una
    // referencia indirecta a un array y 229 páginas salían vacías) y
    // la verificación no lo veía, porque solo cuenta lo que la propia
    // extracción vio. Las páginas escaneadas cuentan como contenido
    // (tienen imagen), así que un libro escaneado no dispara el aviso.
    {
        let total = pdf.paginas_totales;
        if total >= 2 {
            let con_contenido = pdf
                .paginas
                .iter()
                .filter(|p| {
                    p.fragmentos.iter().any(|f| !f.texto.trim().is_empty())
                        || !p.imagenes.is_empty()
                })
                .count();
            if con_contenido * 2 < total {
                // (v0.34) El guardia dispara el diagnóstico E005 y
                // queda en el log: antes solo era un aviso en el
                // reporte y el motivo no tenía código.
                reporte.diagnostico_codigo = Some(CodigoError::SinContenidoLegible);
                reporte.diagnostico_detalle = format!(
                    "solo {} de {} páginas aportaron contenido legible (texto o imagen)",
                    con_contenido, total
                );
                log_aviso(
                    Some(CodigoError::SinContenidoLegible),
                    "contenido",
                    &format!(
                        "solo {} de {} páginas aportaron contenido legible (texto o imagen): la mayoría de las páginas salió vacía",
                        con_contenido, total
                    ),
                );
                reporte.avisos.push(format!(
                    "¡ATENCIÓN! Solo {} de {} páginas aportaron contenido legible (texto o imagen): la mayoría de las páginas salió vacía. Revisa el documento Word antes de usarlo: puede que falte gran parte del contenido del PDF original.",
                    con_contenido, total
                ));
            }
        }
    }
    reporte.paginas_con_imagen = rep_rec.paginas_fondo;
    reporte.imagenes_fondo = rep_rec.imagenes_fondo;
    reporte.imagenes_fondo_pagina = rep_rec.imagenes_fondo_pagina;
    reporte.paginas_fondo_color = rep_rec.paginas_fondo_color;
    reporte.colores_fondo = rep_rec.colores_fondo;
    reporte.imagenes_dudosas = rep_rec.imagenes_dudosas;
    reporte.imagenes_ancho_completo = rep_rec.imagenes_ancho_completo;
    reporte.imagenes = rep_rec.imagenes;
    reporte.imagenes_fallidas = rep_rec.imagenes_fallidas;
    reporte.hipervinculos = rep_rec.hipervinculos;
    reporte.enlaces_internos = rep_rec.enlaces_internos;
    reporte.marcadores = rep_rec.marcadores;
    reporte.indice_marcadores = pdf.indice_marcadores.len();
    reporte.dibujos_agrupados = rep_rec.dibujos_agrupados;
    reporte.racimos_dibujos = rep_rec.racimos_dibujos;
    reporte.etiquetas_pagina = pdf.etiquetas_pagina.clone();
    reporte.tiene_javascript = pdf.tiene_javascript;
    // JavaScript (v0.18): el código no se convierte y nunca se
    // ejecuta; el aviso va en la lista de avisos (no como línea
    // suelta) para que la app y las herramientas lo recojan igual
    // que el resto de avisos.
    if pdf.tiene_javascript {
        reporte.avisos.push(
            "El PDF trae JavaScript: no se convirtió (Word no lo ejecuta en un documento convertido) y no se ejecutó durante la conversión"
                .to_string(),
        );
    }
    reporte.listas = rep_rec.listas;
    reporte.notas_pie = rep_rec.notas_pie;
    reporte.celdas_combinadas = rep_rec.celdas_combinadas;
    reporte.texto_rotado = rep_rec.texto_rotado;
    reporte.columnas = rep_rec.columnas;
    // Los avisos de la reconstrucción se AÑADEN a los que ya trae el
    // reporte (cifrado, campos de formulario, páginas giradas...): la
    // asignación anterior los borraba y el reporte salía sin avisos
    // aunque el PDF estuviera cifrado o el formulario vacío (bug
    // encontrado en la v0.15 al comparar los corpus: 13 archivos de
    // formulario pasaban a LIMPIO sin merecerlo).
    reporte.avisos.extend(rep_rec.avisos);
    reporte.interlineado_celdas = doc.interlineado_celdas;
    reporte.paso_cuerpo = doc.paso_cuerpo;
    reporte.despues_cuerpo_pt = doc.despues_cuerpo_pt;
    reporte.saltos_pagina = rep_rec.saltos_pagina;
    reporte.pliegos_partidos = rep_rec.pliegos_partidos;
    reporte.imposiciones_partidas = rep_rec.imposiciones_partidas;
    reporte.texto_lomo_descartado = rep_rec.texto_lomo_descartado;
    reporte.dibujos_rasterizados = rep_rec.dibujos_rasterizados;
    reporte.dibujos_vacios_descartados = rep_rec.dibujos_vacios_descartados;
    reporte.formas_blancas_descartadas = rep_rec.formas_blancas_descartadas;
    reporte.texto_claro_oscurecido = rep_rec.texto_claro_oscurecido;
    reporte.anclas_a_linea = rep_rec.anclas_a_linea;
    reporte.columnas_eliminadas = rep_rec.columnas_eliminadas;
    reporte.espaciadores_eliminados = rep_rec.espaciadores_eliminados;
    reporte.capitulares_eliminadas = rep_rec.capitulares_eliminadas;
    reporte.bandas_eliminadas = rep_rec.bandas_eliminadas;
    reporte.cuadros_desenvueltos = rep_rec.cuadros_desenvueltos;
    reporte.fondos_pagina_a_linea = rep_rec.fondos_pagina_a_linea;
    reporte.saltos_eliminados = rep_rec.saltos_eliminados;
    reporte.figuras_en_columna = rep_rec.figuras_en_columna;
    reporte.figuras_unidas_pie = rep_rec.figuras_unidas_pie;
    reporte.figuras_ancladas = rep_rec.figuras_ancladas;
    reporte.fondos_reanclados_a_pie = rep_rec.fondos_reanclados_a_pie;
    reporte.pies_anclados = rep_rec.pies_anclados;
    reporte.pies_unidos = rep_rec.pies_unidos;
    reporte.fragmentos_fusionados = rep_rec.fragmentos_fusionados;
    reporte.formas_nativas = rep_rec.formas_nativas;
    reporte.formas_lineas = rep_rec.formas_lineas;
    reporte.formas_rectangulos = rep_rec.formas_rectangulos;
    reporte.formas_triangulos = rep_rec.formas_triangulos;
    reporte.formas_elipses = rep_rec.formas_elipses;
    reporte.formas_libres = rep_rec.formas_libres;
    reporte.texto_invisible += rep_rec.texto_invisible;
    reporte.superindices = rep_rec.superindices;
    reporte.subindices = rep_rec.subindices;
    reporte.comentarios = rep_rec.comentarios;
    reporte.resaltados = rep_rec.resaltados;
    reporte.cuadros_texto = rep_rec.cuadros_texto;
    reporte.pie_numero = rep_rec.pie_numero;
    reporte.encabezado_repetido = rep_rec.encabezado_repetido;
    reporte.pie_repetido = rep_rec.pie_repetido;
    // Folios impresos medidos (v0.42): van al pgNumType cuando el PDF
    // no trae /PageLabels.
    reporte.folios_medidos = doc.folios_medidos.len();
    reporte.folios_desfase = doc.desfase_folio;
    reporte.anotaciones_sin_equivalente = rep_rec.anotaciones_sin_equivalente;
    reporte.fuente_principal = fuente_principal(&doc);
    reporte.fuentes_mapeadas = pdf.fuentes_mapeadas.clone();
    if rep_rec.imagenes_membrete > 0 {
        reporte.avisos.push(
            "La imagen de fondo/membrete se puso como encabezado del documento (detrás del texto).".to_string(),
        );
    }
    // Fondo de una sola página (v0.42, punto 9): va en el cuerpo,
    // anclado detrás del texto en su página, no al encabezado.
    if rep_rec.imagenes_fondo_pagina > 0 {
        reporte.avisos.push(
            "Una imagen de página completa que solo aparece una vez va anclada detrás del texto en su propia página (no como encabezado, para que no se repita en otras páginas ni se desplace a otra página).".to_string(),
        );
    }
    // Páginas giradas sin estructura (v0.18): el orden de lectura ya
    // no es aproximado — sigue la página tal como se ve (la geometría
    // se gira a espacio de visualización). Queda el aviso porque en
    // diseños complejos (tablas o varias columnas en la página girada)
    // el orden puede no ser exacto. Las giradas CON estructura ya no
    // llevan este aviso (v0.14): su orden viene del árbol.
    let rotadas_sin_estructura =
        reporte.paginas_rotadas - reporte.paginas_rotadas_con_estructura;
    if rotadas_sin_estructura > 0 {
        reporte.avisos.push(
            format!("Hay {} página(s) girada(s) (/Rotate 90/270) sin estructura etiquetada: el tamaño y la orientación de la hoja se respetan y el orden de lectura sigue la página tal como se ve; en diseños complejos (tablas o varias columnas) puede ser aproximado.", rotadas_sin_estructura),
        );
    }
    if !reporte.paginas_solo_invisible.is_empty() {
        reporte.avisos.push(format!(
            "La(s) página(s) {} solo traía(n) texto invisible (Tr 3): no salió nada de ellas en el Word.",
            reporte
                .paginas_solo_invisible
                .iter()
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if tiene_portada(&doc) {
        reporte.avisos.push(
            "La portada (imagen de página completa) va a sangre en su propia sección, sin encabezado ni pie.".to_string(),
        );
    }
    if rep_rec.regiones_degradadas > 0 {
        // (v0.78, R95) El aviso lleva el número.
        reporte.avisos.push(format!(
            "{} zona(s) que parecían tablas no se pudieron reconstruir como \
             tabla con seguridad y se dejaron como líneas de texto.",
            rep_rec.regiones_degradadas
        ));
    }
    // PDF escaneado: páginas sin texto, solo imagen. El documento
    // convertido muestra esas páginas como imágenes y su texto no es
    // editable. Se cuenta desde las
    // páginas extraídas (sin fragmentos de texto y con imagen), no desde
    // la reconstrucción: una página escaneada puede clasificarse como
    // portada o fondo y no aparecer como "solo imagen" allí.
    if reporte.paginas_escaneadas > 0 {
        if reporte.paginas_escaneadas >= reporte.paginas {
            reporte.avisos.push(
                "Este PDF parece escaneado: no tiene texto seleccionable, \
                 solo imágenes de las páginas. El documento convertido \
                 muestra las páginas como imágenes y el texto no es editable."
                    .to_string(),
            );
        } else {
            reporte.avisos.push(format!(
                "{} de {} páginas no tienen texto, solo imagen (parecen \
                 escaneadas): esas páginas salen como imágenes y su texto no \
                 es editable.",
                reporte.paginas_escaneadas, reporte.paginas
            ));
        }
    }

    // VERA (v0.41): tercer paso — escribe el borrador,
    // lo relee y ajusta anclas, sangrías de párrafo y de tabla contra
    // la geometría del PDF (3 comprobaciones VERA con reacomodo, v0.64 R38).
    // fallback es el borrador sin ajustar: nunca hace fallar la
    // conversión. En modo limpio (v0.43) se salta entero: VERA ajusta
    // sangrías medidas y reinyectaría en el documento limpio
    // exactamente el formato directo que el modo limpio quita.
    if config.modo == ModoSalida::Fiel {
        let resumen_comparador = crate::vera::comparar_y_ajustar(&mut doc, &pdf, config);
        reporte.comparador_ajustados = resumen_comparador.ajustados();
        reporte.comparador_resumen = resumen_comparador.como_texto();
        log_info(None, "vera", &reporte.comparador_resumen);
        // (v0.77, R86) Elementos sin correspondencia = aviso
        // declarado: qué pasa — VERA terminaba «sin ajustes» con
        // 111/360 elementos sin pareja y el diagnóstico decía
        // «Sin errores»; por qué importa — lo que VERA no pudo
        // emparejar no está verificado, y decirlo es la diferencia
        // entre medir y suponer.
        if resumen_comparador.sin_correspondencia > 0 {
            reporte.avisos.push(format!(
                "VERA: {} elemento(s) del PDF sin correspondencia en el Word (de {} comparados): no se pudieron verificar contra el plano declarado; revisa la verificación renderizada.",
                resumen_comparador.sin_correspondencia,
                resumen_comparador.comparados_ancla
                    + resumen_comparador.comparados_parrafo
                    + resumen_comparador.comparados_tabla
            ));
        }
        if let Some(fallo) = &resumen_comparador.fallo {
            reporte.avisos.push(format!(
                "VERA no pudo ajustar el borrador ({}); el documento se entrega sin ajustar.",
                fallo
            ));
            log_aviso(None, "vera", fallo);
        }
    } else {
        reporte.comparador_ajustados = 0;
        reporte.comparador_resumen =
            "VERA: modo limpio, sin ajuste geométrico".to_string();
    }
    let docx = escribir_docx(&doc).map_err(|e| {
        // (v0.34) Fallo al escribir el Word: siempre E010 (el archivo
        // de entrada ya se leyó bien; lo que falló es la escritura
        // del .docx), con el motivo original como detalle.
        let en = ErrorNwish::nuevo(CodigoError::EscrituraDocx, e.to_string())
            .con_contexto("escritura del .docx");
        log_error(
            Some(en.codigo),
            "escritura del .docx",
            &format!("{}: {}", en.codigo.titulo(), en.detalle),
        );
        en.a_box()
    })?;
    // Doble pasada de verificación (v0.13, precisión antes que
    // velocidad): releer el .docx escrito y compararlo con el PDF
    // original. Lo que falte o sobre va al reporte como aviso. La
    // tolerancia cubre lo que Word representa sin texto literal: los
    // marcadores de lista (los numera solo), los números de página del
    // pie (campo PAGE) y las referencias de nota al pie. Un desajuste
    // mayor es pérdida real (o contenido duplicado/inventado) y se
    // avisa con números.
    {
        let ver = crate::verificacion::verificar(
            &pdf,
            &doc,
            rep_rec.listas,
            rep_rec.tablas,
            rep_rec.dibujos_rasterizados,
            // colores_fondo ya se movió a `reporte` arriba.
            &reporte.colores_fondo,
            &docx,
            config,
        );
        reporte.palabras_pdf = ver.palabras_pdf;
        reporte.palabras_docx = ver.palabras_docx;
        reporte.densidad_espacios_pdf =
            crate::verificacion::densidad_espacios_100(ver.caracteres_pdf, ver.espacios_pdf);
        reporte.densidad_espacios_docx =
            crate::verificacion::densidad_espacios_100(ver.caracteres_docx, ver.espacios_docx);
        reporte.tablas_docx = ver.tablas_docx;
        reporte.medios_docx = ver.medios_docx;
        reporte.medios_esperados = ver.medios_esperados;
        let tolerancia = (ver.palabras_pdf * 2 / 100).max(10);
        // (v0.87, R135) Las palabras de artefacto descartadas están
        // en el denominador (palabras_pdf) pero no se esperan en el
        // Word: su descarte es declarado, no una pérdida.
        let esperadas = ver
            .palabras_pdf
            .saturating_sub(ver.marcadores_lista)
            .saturating_sub(ver.palabras_artefacto_descartadas);
        let faltan = esperadas.saturating_sub(ver.palabras_docx);
        let sobran = ver.palabras_docx.saturating_sub(esperadas);
        if faltan > tolerancia {
            reporte.avisos.push(format!(
                "Verificación (doble pasada): el Word trae {} palabras y el PDF trae {} ({} son marcadores de lista que Word numera solo): faltan {} palabras del PDF.",
                ver.palabras_docx, ver.palabras_pdf, ver.marcadores_lista, faltan
            ));
        }
        if sobran > tolerancia {
            reporte.avisos.push(format!(
                "Verificación (doble pasada): el Word trae {} palabras más que el PDF ({} frente a {} esperadas): puede haber contenido duplicado o inventado.",
                sobran, ver.palabras_docx, esperadas
            ));
        }
        // Pegado de palabras (D3, v0.52): la densidad de espacios del
        // Word colapsó. El conteo por palabras no ve este defecto
        // porque las palabras pegadas cuentan como una sola en ambos
        // lados, así que el aviso compara la densidad con lo normal
        // en texto (7-14 por cada 100 caracteres, medido en los 4
        // documentos de control) e incluye la del PDF, que también
        // sale pegada porque se calcula con la misma regla de huecos.
        if crate::verificacion::pegado_palabras(&ver) {
            reporte.avisos.push(format!(
                "Verificación (doble pasada): el Word trae solo {:.1} espacios por cada 100 caracteres ({:.1} en el PDF; lo normal en texto es 7-14): las palabras pueden estar pegadas. El conteo por palabras no ve este defecto porque las palabras pegadas cuentan como una sola en ambos lados ({} palabras en el PDF, {} en el Word, con {} caracteres en el Word).",
                reporte.densidad_espacios_docx,
                reporte.densidad_espacios_pdf,
                ver.palabras_pdf,
                ver.palabras_docx,
                ver.caracteres_docx
            ));
        }
        if ver.tablas_docx != ver.tablas_esperadas {
            reporte.avisos.push(format!(
                "Verificación (doble pasada): el Word trae {} tablas y se detectaron {} en el PDF.",
                ver.tablas_docx, ver.tablas_esperadas
            ));
        }
        if ver.medios_docx < ver.medios_esperados {
            reporte.avisos.push(format!(
                "Verificación (doble pasada): el Word trae {} imágenes y el PDF trae {} (distintas): faltan {} imágenes.",
                ver.medios_docx,
                ver.medios_esperados,
                ver.medios_esperados - ver.medios_docx
            ));
        }
        if ver.medios_docx != ver.medios_escritos {
            reporte.avisos.push(format!(
                "Verificación (doble pasada): el archivo .docx trae {} imágenes y se escribieron {} (error interno al empaquetar).",
                ver.medios_docx, ver.medios_escritos
            ));
        }
    }
    // Verificación visual por página (v0.35, fidelidad antes que
    // velocidad): compara el .docx escrito con el PDF original,
    // página por página (palabras, colores dominantes, imágenes).
    // Se compara contra las páginas EXPANDIDAS (pliegos e
    // imposiciones partidos, en el mismo orden que las ve la
    // reconstrucción): el .docx tiene un segmento por cada una.
    // Queda como chequeo permanente después de cada versión.
    {
        let paginas_expandidas =
            crate::reconstruccion::paginas_expandidas(&pdf.paginas, config);
        let vis = crate::verificacion_visual::verificar_visual(&paginas_expandidas, &docx, config);
        // (v0.78, R95) Con regiones degradadas la similitud media se
        // topa bajo el umbral: mide palabras/colores/imágenes, no
        // la estructura de tabla perdida.
        reporte.visual_media = if reporte.regiones_degradadas > 0 {
            let tope = (84.0 - 2.0 * (reporte.regiones_degradadas - 1) as f32).max(70.0);
            vis.media.min(tope)
        } else {
            vis.media
        };
        // (v0.87, R135) Con texto de artefacto descartado la
        // similitud no puede ser 100%: se topa en 99,9. El descarte
        // es legítimo y va declarado con su conteo en el reporte;
        // la nota mide lo que llegó, pero no puede fingir que no se
        // quitó nada (antes: 100% sobre el documento mutilado).
        if reporte.artefactos.descartados_palabras() > 0 {
            reporte.visual_media = reporte.visual_media.min(99.9);
        }
        // (v0.91, R140) Denominador independiente: la nota se
        // recalcula contra lo que el original declara (censo),
        // no contra lo que la extracción conservó. Una página
        // declarada sin contenido legible puntúa 0 (antes salía
        // vacía en ambos lados y puntuaba 100: un truncado tras
        // la página 1 daba similitud 100%), las que el árbol
        // declara y no aparecieron cuentan en el denominador, y
        // con pérdida parcial la nota se topa en 99,9.
        let perdida = crate::verificacion::perdida_independiente(&pdf);
        reporte.censo_paginas_perdidas = perdida.paginas_perdidas.clone();
        let puntuaciones: Vec<(u32, f32)> = vis
            .paginas
            .iter()
            .map(|pv| (pv.pagina, pv.puntuacion))
            .collect();
        reporte.visual_media = crate::verificacion::nota_con_denominador_independiente(
            reporte.visual_media,
            vis.global,
            &puntuaciones,
            &perdida,
        );
        reporte.visual_peor_paginas = vis.peor;
        for numero in &perdida.paginas_perdidas {
            if !reporte
                .visual_peor_paginas
                .iter()
                .any(|pv| pv.pagina == *numero)
            {
                reporte.visual_peor_paginas.push(
                    crate::verificacion_visual::PaginaVisual {
                        pagina: *numero,
                        puntuacion: 0.0,
                        perdida_independiente: true,
                        ..Default::default()
                    },
                );
            }
        }
        reporte
            .visual_peor_paginas
            .sort_by(|a, b| a.puntuacion.partial_cmp(&b.puntuacion).unwrap_or(std::cmp::Ordering::Equal));
        if !perdida.paginas_perdidas.is_empty() || perdida.paginas_faltantes_arbol > 0 {
            let lista: Vec<String> = perdida
                .paginas_perdidas
                .iter()
                .map(|n| n.to_string())
                .collect();
            reporte.avisos.push(format!(
                "Verificación (denominador independiente): el original declara {} página(s) y {} no aportaron contenido legible{}: su contenido no está en el Word y la similitud se calculó con esas páginas puntuando 0, no sobre lo conservado.",
                perdida.denominador_paginas,
                perdida.paginas_perdidas.len() + perdida.paginas_faltantes_arbol,
                if lista.is_empty() {
                    String::new()
                } else {
                    format!(" (pág. {})", lista.join(", "))
                }
            ));
        } else if perdida.perdida_parcial && !pdf.censo.eof_presente {
            reporte.avisos.push(
                "Verificación (denominador independiente): el archivo no trae su marca %%EOF final y puede estar truncado; la similitud se topó en 99,9% porque no se puede certificar que el original esté completo."
                    .to_string(),
            );
        }
        reporte.visual_global = vis.global;
        reporte.visual_segmentos = vis.segmentos;
        // (v0.76, R79) Similitud baja = aviso declarado: qué pasa
        // — el diagnóstico decía «Sin errores» con 53,8 % de
        // similitud visual; por qué importa — una conversión así
        // no es un éxito silencioso, es una conversión con
        // desviaciones que revisar.
        if reporte.visual_media < 85.0 && reporte.paginas > 0 {
            reporte.avisos.push(format!(
                "Verificación visual: similitud media baja ({:.1}% < 85%): el Word se aparta del PDF; revisa las páginas peores del reporte y la verificación renderizada.",
                reporte.visual_media
            ));
        }
    }
    // Verificación contra el renderizado (v0.74, R63): si se pidió,
    // el borrador se renderiza con el renderizador de prueba y las
    // desviaciones visibles se cuentan en el reporte. Un fallo no
    // tumba la conversión: la métrica queda declarada no medida.
    if config.verificar_render {
        match crate::verificacion_render::verificar_render(bytes, &docx, config) {
            Ok(m) => {
                // (v0.77, R86) Desviaciones visibles = aviso
                // declarado con números: nunca «sin errores» si
                // el render muestra palabras fuera de sitio, no
                // visibles, en otra página o formas vacías.
                if m.desviaciones() > 0 {
                    reporte.avisos.push(format!(
                        "Verificación renderizada (WordCraft, no Word real): {} desviación(es) visible(s) — {} palabra(s) fuera de sitio de {} medidas (≤3 pt), {} no visible(s), {} en página distinta, {} forma(s) vacía(s), {} página(s) frente a {} del PDF. Detalle en la línea de verificación renderizada del reporte.",
                        m.desviaciones(),
                        m.fuera_de_sitio,
                        m.palabras_medidas,
                        m.no_visibles,
                        m.en_otra_pagina,
                        m.formas_vacias,
                        m.paginas_render,
                        m.paginas_pdf
                    ));
                }
                reporte.render_metrica = Some(m);
            }
            Err(e) => reporte.render_error = Some(e),
        }
    }
    // Contenido cortado por el límite de tokens (v0.12, guarda contra
    // bucles infinitos en content streams dañados).
    for p in &pdf.paginas {
        if p.contenido_truncado {
            // (v0.34) Contenido cortado: queda en el log con su
            // código E007 y la página, además del aviso del reporte.
            log_aviso(
                Some(CodigoError::FlujoTruncado),
                &format!("página {}", p.numero),
                "el contenido estaba dañado o era demasiado complejo y se procesó solo en parte; puede faltar texto",
            );
            reporte.avisos.push(format!(
                "Página {}: el contenido estaba dañado o era demasiado complejo y se procesó solo en parte; puede faltar texto.",
                p.numero
            ));
        }
        // Cota global de memoria (v0.95, R150): degradación
        // declarada, nunca silencio ni muerte por OOM.
        if p.cota_memoria {
            log_aviso(
                Some(CodigoError::LimiteRecurso),
                &format!("página {}", p.numero),
                "se alcanzó la cota de memoria del motor y el resto del contenido de la página no se procesó; puede faltar texto",
            );
            reporte.avisos.push(format!(
                "Página {}: se alcanzó la cota de memoria del motor (elementos y texto por página y por documento, contra bombas de operadores) y el resto del contenido de la página no se procesó; puede faltar texto.",
                p.numero
            ));
        }
        // (v0.43, punto 5) CropBox descartado por sospechoso: el
        // porcentaje medido queda en el aviso; la página se convirtió
        // con toda la hoja (MediaBox), no con el CropBox. (v0.45, WE)
        // Si el descarte vino por una figura entera fuera, el aviso
        // lo dice: el porcentaje de texto no lo explica.
        if let Some(frac) = p.cropbox_descartado {
            if p.cropbox_descartado_por_figura {
                reporte.avisos.push(format!(
                    "Página {}: el CropBox del PDF parece un artefacto de la mesa de trabajo (esconde una figura entera fuera de él y el {:.0}% del texto queda fuera) y no se recortó con él; se usó toda la hoja.",
                    p.numero,
                    frac * 100.0
                ));
            } else {
                reporte.avisos.push(format!(
                    "Página {}: el CropBox del PDF parece un artefacto de la mesa de trabajo (el {:.0}% del texto queda fuera de él) y no se recortó con él; se usó toda la hoja.",
                    p.numero,
                    frac * 100.0
                ));
            }
        }
    }
    reporte.caracteres_saneados = tomar_caracteres_saneados();
    reporte.rechazos_columnas = tomar_rechazos_columnas();
    // Auditoría de medios huérfanos (v0.42, punto 9): es AVISO, no
    // fallo — la conversión es usable, pero ninguna imagen debe
    // perderse en silencio. Si la lista no está vacía, esas imágenes
    // están en word/media sin que ningún dibujo las use: no se ven.
    reporte.imagenes_huerfanas = tomar_imagenes_huerfanas();
    if !reporte.imagenes_huerfanas.is_empty() {
        let detalle = format!(
            "¡ATENCIÓN! {} imagen(es) del paquete no las usa ningún dibujo y no se ven en el Word: {}. Están en word/media pero su dibujo no se emitió.",
            reporte.imagenes_huerfanas.len(),
            reporte.imagenes_huerfanas.join(", ")
        );
        log_aviso(None, "auditoría de medios", &detalle);
        reporte.avisos.push(detalle);
    }
    if reporte.caracteres_saneados > 0 {
        reporte.avisos.push(format!(
            "El PDF trae {} código(s) de glifo ilegales en XML 1.0 (fuentes sin ToUnicode, sobre todo de LaTeX): se mapearon a su carácter real (ligaduras, griegas, símbolos) o se eliminaron para que el Word abra.",
            reporte.caracteres_saneados
        ));
    }
    Ok((docx, reporte))
}

/// Convierte un archivo PDF en un archivo .docx.
/// Devuelve el reporte de conversión.
pub fn convertir_pdf_a_word_archivo(
    entrada: &Path,
    salida: &Path,
) -> Result<ReporteConversion, Box<dyn Error>> {
    convertir_pdf_a_word_archivo_con_contrasena(entrada, salida, None)
}

/// Como `convertir_pdf_a_word_archivo`, con una contraseña para PDFs
/// cifrados (v0.15, Paquete C).
pub fn convertir_pdf_a_word_archivo_con_contrasena(
    entrada: &Path,
    salida: &Path,
    contrasena: Option<&str>,
) -> Result<ReporteConversion, Box<dyn Error>> {
    convertir_pdf_a_word_archivo_con_config(entrada, salida, contrasena, Config::default())
}

/// Como `convertir_pdf_a_word_archivo_con_contrasena`, con la
/// configuración completa (v0.43): aquí entra el modo de salida.
pub fn convertir_pdf_a_word_archivo_con_config(
    entrada: &Path,
    salida: &Path,
    contrasena: Option<&str>,
    config: Config,
) -> Result<ReporteConversion, Box<dyn Error>> {
    // (v0.34) No se pudo leer el archivo de entrada: código E001 y
    // log con la ruta; antes subía el error de io sin clasificar.
    let bytes = std::fs::read(entrada).map_err(|e| {
        let en = ErrorNwish::de_error(&e)
            .con_contexto(format!("archivo {}", entrada.display()));
        log_error(
            Some(en.codigo),
            &format!("archivo {}", entrada.display()),
            &format!("{}: {}", en.codigo.titulo(), en.detalle),
        );
        en.a_box()
    })?;
    let (docx, mut reporte) = convertir_pdf_a_word_con_config(&bytes, contrasena, config)?;
    std::fs::write(salida, docx).map_err(|e| {
        // (v0.34) No se pudo escribir el .docx: código E010 y log.
        let en = ErrorNwish::nuevo(CodigoError::EscrituraDocx, e.to_string())
            .con_contexto(format!("archivo {}", salida.display()));
        log_error(
            Some(en.codigo),
            &format!("archivo {}", salida.display()),
            &format!("{}: {}", en.codigo.titulo(), en.detalle),
        );
        en.a_box()
    })?;
    // Adjuntos (v0.15, Paquete C): se extraen junto al .docx, en una
    // carpeta hermana "<nombre>_adjuntos", con nombres saneados (sin
    // separadores ni "..") y sin sobrescribir los que ya existan.
    if !reporte.adjuntos_datos.is_empty() {
        let tallo = salida
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "documento".to_string());
        let carpeta = salida
            .parent()
            .map(|p| p.join(format!("{}_adjuntos", tallo)))
            .unwrap_or_else(|| std::path::PathBuf::from(format!("{}_adjuntos", tallo)));
        if std::fs::create_dir_all(&carpeta).is_ok() {
            reporte.adjuntos_carpeta = carpeta.to_string_lossy().into_owned();
            for (nombre, datos) in &reporte.adjuntos_datos {
                let seguro = sanear_nombre_adjunto(nombre);
                let mut destino = carpeta.join(&seguro);
                let mut n = 2;
                while destino.exists() {
                    let (base, ext) = match seguro.rfind('.') {
                        Some(p) if p > 0 => (&seguro[..p], &seguro[p..]),
                        _ => (seguro.as_str(), ""),
                    };
                    destino = carpeta.join(format!("{} ({}).{}", base, n, ext.trim_start_matches('.')));
                    // Si no había extensión, el formato anterior deja
                    // un punto final: corregirlo.
                    if ext.is_empty() {
                        destino = carpeta.join(format!("{} ({})", base, n));
                    }
                    n += 1;
                }
                match std::fs::write(&destino, datos) {
                    Ok(()) => reporte.adjuntos_extraidos += 1,
                    Err(e) => reporte.avisos.push(format!(
                        "No se pudo extraer el adjunto {}: {}",
                        nombre, e
                    )),
                }
            }
        } else {
            reporte.avisos.push(format!(
                "El PDF trae {} adjunto(s), pero no se pudo crear la carpeta de extracción.",
                reporte.adjuntos_datos.len()
            ));
        }
    }
    Ok(reporte)
}

/// Nombre de archivo seguro para un adjunto extraído (v0.15): solo el
/// nombre base (sin directorios), sin "..", y solo caracteres seguros.
fn sanear_nombre_adjunto(nombre: &str) -> String {
    let base = nombre
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(nombre)
        .trim();
    let mut limpio = String::new();
    for c in base.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')') {
            limpio.push(c);
        } else {
            limpio.push('_');
        }
    }
    let limpio = limpio.trim_matches(|c| c == '.' || c == ' ').to_string();
    if limpio.is_empty() || limpio == ".." {
        "adjunto".to_string()
    } else {
        limpio
    }
}
