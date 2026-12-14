//! Configuración del motor (v0.36, Part B).
//!
//! Reúne en un solo lugar los umbrales que antes eran literales
//! desperdigados por la reconstrucción. Cada campo documenta dónde
//! se usa y cuál era su valor literal. `Default` reproduce el
//! comportamiento exacto de v0.35: cambiar un valor cambia la salida,
//! así que los valores por defecto son los medidos, no estimados.
//!
//! Cableado en v0.36: `reconstruir` y `reconstruir_pagina` reciben
//! `&Config`; `lineas_a_parrafos` también; `paso_linea_max_factor` se
//! usa en `lineas_a_parrafos`.
//!
//! Cableado en v0.41 (punto 5): `espacio_factor` (`Linea::corridas`,
//! `texto_linea`, `partir_lineas_tamano_mixto`), `tolerancia_base_pt`
//! (`sublineas_de_linea`), `hueco_segmento_min_pt`
//! (`segmentos_de_linea`, todos sus llamadores), `solape_figura`
//! (`sombreado_de_area`, `lineas_a_parrafos`) y los dos
//! desplazamientos LO (`ajustar_pagina_capitulo`,
//! `anclar_lado_a_lado`). `agrupar_lineas` NO necesita `&Config`: no
//! usa el umbral de espacio ni llama a las funciones que lo usan.
//!
//! Cableado en v0.42 (punto 6, M9 + inventario de literales): los
//! umbrales del comparador (`comparador_*`, antes consts en
//! `comparador.rs`), los de título (`titulo_*`, antes consts locales
//! en `partir_lineas_tamano_mixto`), los de racimos de dibujos
//! (`dibujos_*`, antes consts en `agrupar_dibujos_densos`), los del
//! rasterizador (`raster_*`, antes consts en `raster.rs`) y los de
//! agrupado de líneas/pies compartidos por comparador y verificación
//! (`pie_zona_pt`, `agrupar_linea_tol_pt`,
//! `agrupar_columna_tol_pt`; el 0.1 de espacio era ya
//! `espacio_factor`). `leer_pdf` (API pública de los ejemplos) sigue
//! sin `&Config` y usa los valores por defecto.

/// Modo de salida de la conversión PDF→Word (v0.43, decisión del
/// usuario 2026-12-04).
///
/// `Fiel` es el comportamiento de v0.42 (anclas, secciones y formas,
/// máxima fidelidad, para libros); `Limpio` es párrafos fluidos con
/// estilos reales de Word, sin anclas ni secciones de columna, fácil
/// de editar (para documentos de trabajo). El modo es una decisión de
/// salida, no de lectura: la extracción es idéntica en ambos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModoSalida {
    /// Comportamiento de v0.42: anclas, secciones, formas, medidas
    /// exactas. Es el valor por defecto: sin flag, la salida es la
    /// misma que en v0.42.
    #[default]
    Fiel,
    /// Párrafos fluidos con estilos de Word; sin anclas, sin secciones
    /// de columna, sin bandas ni espaciadores medidos; VERA no se
    /// aplica (sus sangrías medidas reinyectarían el formato directo
    /// que este modo quita).
    Limpio,
}

/// Umbrales de la reconstrucción PDF→Word.
#[derive(Debug, Clone)]
pub struct Config {
    /// Hueco mínimo (pt) para partir una línea en segmentos
    /// (`segmentos_de_linea`, en `reconstruir_pagina`): un hueco mayor
    /// que este entre dos fragmentos es un cambio de columna, no un
    /// espacio. Cableado en v0.36.
    pub hueco_segmento_min_pt: f32,
    /// Solape mínimo (fracción del área, 0..1) para considerar que un
    /// rectángulo tapa una figura (`lineas_a_parrafos`). Cableado en v0.36.
    pub solape_figura: f32,
    /// Tope del paso de línea medido: el paso de línea de un párrafo se
    /// acota a [tamaño, este factor × tamaño]
    /// (`lineas_a_parrafos`). Cableado en v0.36.
    pub paso_linea_max_factor: f32,
    /// Factor del tamaño de fuente para detectar un espacio: un hueco
    /// mayor que este factor × tamaño es un espacio real, no la
    /// partición de una palabra en el TJ del PDF (`texto_linea`,
    /// `Linea::corridas`, `partir_lineas_tamano_mixto`). Cableado en
    /// v0.41.
    pub espacio_factor: f32,
    /// Tolerancia (pt) para agrupar dos líneas base en el mismo
    /// renglón al dividir líneas finas (`sublineas_de_linea`, antes
    /// `dividir_lineas_por_base`). Cableado en v0.41.
    pub tolerancia_base_pt: f32,
    /// Tolerancia (pt) de la división de líneas por línea base fina.
    /// (v0.41) Sin literal asociado: el 0.5 es la distancia de ejemplo
    /// del comentario de `sublineas_de_linea` ("dos líneas base a 0.5 pt
    /// son dos renglones distintos"), no un umbral del código. Se
    /// conserva el campo para no romper la API; el umbral real es
    /// `tolerancia_base_pt`.
    pub tolerancia_linea_pt: f32,
    /// Desplazamiento (pt) que añade el ajuste de página de capítulo
    /// (`ajustar_pagina_capitulo`, en `reconstruccion.rs`): era la
    /// constante DESPLAZAMIENTO_LO_PT. Cableado en v0.41.
    pub desplazamiento_lo_pt: f32,
    /// Desplazamiento (pt) del anclaje lado a lado
    /// (`anclar_lado_a_lado`, en `reconstruccion.rs`): era la constante
    /// DESPLAZAMIENTO_LO_PT_LADO_A_LADO. Cableado en v0.41.
    pub desplazamiento_lo_pt_lado_a_lado: f32,
    /// Tolerancia de posición (pt) al emparejar un elemento del Word
    /// con uno del PDF (`emparejar`, `medir_ancla_rect`, en
    /// `comparador.rs`): era la constante TOL_POS_PT. Cableado en v0.42.
    pub comparador_tol_pos_pt: f32,
    /// Tolerancia de tamaño (pt) al emparejar (`emparejar`,
    /// `medir_ancla_rect`): era TOL_TAM_PT. Cableado en v0.42.
    pub comparador_tol_tam_pt: f32,
    /// Desviación mínima (pt) para ajustar (`medir_ancla_rect`,
    /// `medir_banda`, `medir_inlines`): era TOL_AJUSTE_PT. Cableado
    /// en v0.42.
    pub comparador_tol_ajuste_pt: f32,
    /// Desviación mínima (pt) para inventar una sangría
    /// (`medir_parrafo`): era UMBRAL_SANGRIA_PT. Cableado en v0.42.
    pub comparador_umbral_sangria_pt: f32,
    /// Desviación mínima (pt) para corregir una sangría ya declarada
    /// (`medir_parrafos`, `medir_tablas`): era TOL_SANGRIA_PT.
    /// Cableado en v0.42.
    pub comparador_tol_sangria_pt: f32,
    /// Rondas de comprobación VERA por conversión
    /// (`comparar_y_ajustar`): analizar → el motor reacomoda →
    /// analizar → corregir → análisis final → último ajuste
    /// (orden del usuario 2026-12-12, v0.64 R38; antes 2 pasadas).
    pub comparador_max_pasadas: usize,
    /// Tope (pt) de la corrección de un hueco vertical en una
    /// ronda (`medir_huecos`, v0.64 R39): el motor mueve el
    /// espacio-antes del elemento siguiente como máximo esto por
    /// ronda; el resto se corrige en las rondas siguientes si la
    /// medición lo sigue pidiendo.
    pub comparador_tope_hueco_pt: f32,
    /// Fracción mínima (0..1) del área visible de una imagen que
    /// cruza el CropBox para recortarla: si lo visible es menos que
    /// esto, la imagen se conserva entera (v0.43, punto 8 — la Fig
    /// 15.1 salía como una franja fina por recortar el ráster a lo
    /// visible). 0.25 = una foto que asoma menos de un cuarto se
    /// conserva entera. Medida (Cosmos, p. 73, CropBox [0 0 612
    /// 612]): la Fig 15.1 mide 163,5×115,2 pt y solo asoman 7 pt de
    /// alto dentro del CropBox — un 6,1% del área —, así que con
    /// 0,25 se conserva entera y sale completa (163×114 pt en el
    /// Word, igual que en el PDF). Por debajo de un cuarto, lo
    /// visible es una franja sin contenido propio; por encima, el
    /// recorte es el sangrado deliberado de la foto (una foto a
    /// sangre muestra la mayor parte de su área) y se recorta.
    pub cropbox_min_visible_frac: f32,
    /// Tope (pt) de una corrección de posición en una pasada
    /// (`medir_ancla_rect`, `medir_banda`, `medir_parrafos`,
    /// `medir_tablas`): era MAX_CORRECCION_PT. Cableado en v0.42.
    pub comparador_max_correccion_pt: f32,
    /// Factor de desempate al emparejar: el mejor candidato debe estar
    /// al menos este factor más cerca que el segundo (`emparejar`,
    /// `medir_ancla_rect`); si no, ambigüedad. Era el literal 3.0.
    /// Cableado en v0.42.
    pub comparador_factor_desempate: f32,
    /// Factor del tamaño de fuente para la caja del párrafo medido: la
    /// caja empieza este factor × tamaño por encima de la primera
    /// baseline (`medir_cuadro_texto`, fórmula de la reconstrucción).
    /// Era el literal 0.9. Cableado en v0.42.
    pub comparador_tope_parrafo_factor: f32,
    /// Sangría mínima (pt) para escribir un ajuste de sangría
    /// (`medir_parrafos`): por debajo es redondeo. Era el literal 0.5.
    /// Cableado en v0.42.
    pub comparador_sangria_min_pt: f32,
    /// Tolerancia (pt) para contar una desviación del escritor
    /// (`medir_cuadro_texto`): la y declarada contra la medida. Era el
    /// literal 1.0. Cableado en v0.42.
    pub comparador_tol_desviacion_pt: f32,
    /// Tamaño mínimo (pt) para tratar una línea de tamaño mixto como
    /// título (`partir_lineas_tamano_mixto`, en `lineas.rs`): era la
    /// const local UMBRAL_TITULO. Cableado en v0.42.
    pub titulo_umbral_pt: f32,
    /// Tolerancia (pt) de tamaño entre fragmentos de una línea de
    /// tamaño mixto (`partir_lineas_tamano_mixto`): era la const local
    /// TOL_TAMANO. Cableado en v0.42.
    pub titulo_tol_tamano_pt: f32,
    /// Umbral (pt) de agrupado de dibujos densos
    /// (`agrupar_dibujos_densos`, en `pdf_entrada_dibujos.rs`): dos
    /// trazos a menos de esto se consideran del mismo racimo. Era la
    /// const local UMBRAL_PT. Cableado en v0.42.
    pub dibujos_umbral_pt: f32,
    /// Mínimo de trazos para agrupar dibujos densos en un racimo
    /// (`agrupar_dibujos_densos`): era MIN_RACIMO. Cableado en v0.42.
    pub dibujos_min_racimo: usize,
    /// Lado máximo (pt) de un dibujo agrupable en un racimo
    /// (`agrupar_dibujos_densos`): era MAX_LADO_PT. Cableado en v0.42.
    pub dibujos_max_lado_pt: f32,
    /// Escala de rasterización (`rasterizar_dibujo`, en `raster.rs`):
    /// 2× = 144 ppp. Era la const ESCALA. Cableado en v0.42.
    pub raster_escala: f32,
    /// Lado máximo del lienzo en píxeles (`rasterizar_dibujo`): un
    /// dibujo de página completa no debe disparar la memoria. Era la
    /// const MAX_LADO_PX. Cableado en v0.42.
    pub raster_max_lado_px: u32,
    /// Fracción mínima de tinta para conservar un dibujo rasterizado
    /// (`rasterizar_dibujo`): era la const MIN_TINTA. Cableado en v0.42.
    pub raster_min_tinta: f32,
    /// Altura (pt) de la zona del pie de página al agrupar fragmentos
    /// en líneas (`lineas_pdf` en `comparador.rs`,
    /// `lineas_texto_pagina` en `verificacion.rs`): lo que cae más
    /// abajo se descarta como pie. Era el literal 55.0. Cableado en v0.42.
    pub pie_zona_pt: f32,
    /// Tolerancia (pt) para agrupar dos fragmentos en el mismo renglón
    /// (`lineas_pdf`, `lineas_texto_pagina`): mismo y ± esto. Era el
    /// literal 2.5. Cableado en v0.42.
    pub agrupar_linea_tol_pt: f32,
    /// Tolerancia (pt) para agrupar dos fragmentos en la misma columna
    /// al leer páginas giradas (`lineas_texto_pagina`): mismo x ± esto.
    /// Era el literal 4.0. Cableado en v0.42.
    pub agrupar_columna_tol_pt: f32,
    /// Modo de salida de la conversión (v0.43): `Fiel` reproduce el
    /// comportamiento de v0.42; `Limpio` emite párrafos fluidos con
    /// estilos reales de Word. Viaja en la `Config` por todo el
    /// pipeline (reconstrucción, VERA, escritor vía `DocumentoSalida`).
    pub modo: ModoSalida,
    /// Verificación contra el renderizado (v0.74, R63): tras
    /// escribir el .docx, renderizarlo con el renderizador de
    /// prueba (WordCraft CLI, dependencia externa declarada) y
    /// contar desviaciones visibles en el reporte. En la
    /// librería por defecto NO (en el teléfono no hay
    /// renderizador); el CLI la activa por defecto desde v0.76
    /// (R79) y sin renderizador el reporte declara la métrica
    /// no medida, nunca inventada.
    pub verificar_render: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            hueco_segmento_min_pt: 10.0,
            solape_figura: 0.5,
            paso_linea_max_factor: 2.5,
            espacio_factor: 0.1,
            tolerancia_base_pt: 0.4,
            tolerancia_linea_pt: 0.5,
            desplazamiento_lo_pt: 29.0,
            desplazamiento_lo_pt_lado_a_lado: 16.5,
            comparador_tol_pos_pt: 12.0,
            comparador_tol_tam_pt: 2.0,
            comparador_tol_ajuste_pt: 0.5,
            comparador_umbral_sangria_pt: 5.0,
            comparador_tol_sangria_pt: 1.0,
            comparador_max_pasadas: 3,
            comparador_tope_hueco_pt: 12.0,
            cropbox_min_visible_frac: 0.25,
            comparador_max_correccion_pt: 12.0,
            comparador_factor_desempate: 3.0,
            comparador_tope_parrafo_factor: 0.9,
            comparador_sangria_min_pt: 0.5,
            comparador_tol_desviacion_pt: 1.0,
            titulo_umbral_pt: 13.0,
            titulo_tol_tamano_pt: 2.0,
            dibujos_umbral_pt: 20.0,
            dibujos_min_racimo: 20,
            dibujos_max_lado_pt: 100.0,
            raster_escala: 2.0,
            raster_max_lado_px: 2048,
            raster_min_tinta: 0.001,
            pie_zona_pt: 55.0,
            agrupar_linea_tol_pt: 2.5,
            agrupar_columna_tol_pt: 4.0,
            modo: ModoSalida::Fiel,
            verificar_render: false,
        }
    }
}

#[cfg(test)]
mod pruebas_config {
    use super::*;

    #[test]
    fn valores_por_defecto_son_los_medidos() {
        let c = Config::default();
        assert!((c.hueco_segmento_min_pt - 10.0).abs() < 0.001);
        assert!((c.solape_figura - 0.5).abs() < 0.001);
        assert!((c.paso_linea_max_factor - 2.5).abs() < 0.001);
        assert!((c.espacio_factor - 0.1).abs() < 0.001);
        assert!((c.tolerancia_base_pt - 0.4).abs() < 0.001);
        assert!((c.tolerancia_linea_pt - 0.5).abs() < 0.001);
        assert!((c.desplazamiento_lo_pt - 29.0).abs() < 0.001);
        assert!((c.desplazamiento_lo_pt_lado_a_lado - 16.5).abs() < 0.001);
        assert!((c.comparador_tol_pos_pt - 12.0).abs() < 0.001);
        assert!((c.comparador_tol_tam_pt - 2.0).abs() < 0.001);
        assert!((c.comparador_tol_ajuste_pt - 0.5).abs() < 0.001);
        assert!((c.comparador_umbral_sangria_pt - 5.0).abs() < 0.001);
        assert!((c.comparador_tol_sangria_pt - 1.0).abs() < 0.001);
        assert_eq!(c.comparador_max_pasadas, 3);
        assert!((c.comparador_tope_hueco_pt - 12.0).abs() < 0.001);
        assert!((c.comparador_max_correccion_pt - 12.0).abs() < 0.001);
        assert!((c.comparador_factor_desempate - 3.0).abs() < 0.001);
        assert!((c.comparador_tope_parrafo_factor - 0.9).abs() < 0.001);
        assert!((c.comparador_sangria_min_pt - 0.5).abs() < 0.001);
        assert!((c.comparador_tol_desviacion_pt - 1.0).abs() < 0.001);
        assert!((c.titulo_umbral_pt - 13.0).abs() < 0.001);
        assert!((c.titulo_tol_tamano_pt - 2.0).abs() < 0.001);
        assert!((c.dibujos_umbral_pt - 20.0).abs() < 0.001);
        assert_eq!(c.dibujos_min_racimo, 20);
        assert!((c.dibujos_max_lado_pt - 100.0).abs() < 0.001);
        assert!((c.raster_escala - 2.0).abs() < 0.001);
        assert_eq!(c.raster_max_lado_px, 2048);
        assert!((c.raster_min_tinta - 0.001).abs() < 0.00001);
        assert!((c.pie_zona_pt - 55.0).abs() < 0.001);
        assert!((c.agrupar_linea_tol_pt - 2.5).abs() < 0.001);
        assert!((c.agrupar_columna_tol_pt - 4.0).abs() < 0.001);
    }

    #[test]
    fn config_es_clonable_y_modificable() {
        let mut c = Config::default();
        c.hueco_segmento_min_pt = 12.0;
        assert!((c.hueco_segmento_min_pt - 12.0).abs() < 0.001);
        assert!((Config::default().hueco_segmento_min_pt - 10.0).abs() < 0.001);
    }

    #[test]
    fn modo_por_defecto_es_fiel() {
        assert_eq!(Config::default().modo, ModoSalida::Fiel);
        assert_eq!(ModoSalida::default(), ModoSalida::Fiel);
    }

    #[test]
    fn modo_limpio_no_afecta_a_los_umbrales() {
        let mut c = Config::default();
        c.modo = ModoSalida::Limpio;
        assert_eq!(c.modo, ModoSalida::Limpio);
        assert!((c.hueco_segmento_min_pt - 10.0).abs() < 0.001);
        assert_eq!(c.comparador_max_pasadas, 3);
        assert!((c.comparador_tope_hueco_pt - 12.0).abs() < 0.001);
        assert_eq!(Config::default().modo, ModoSalida::Fiel);
    }
}
