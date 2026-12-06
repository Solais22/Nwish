//! VERA con ojos (v0.45): verificación VISUAL por píxeles.
//!
//! VERA (v0.41, `vera.rs`) compara geometría DECLARADA: lo que el
//! motor escribió en el .docx contra lo que el PDF dice. Eso no caza
//! defectos que solo existen en el render: el chequeo visual del
//! motor decía 100,0% en el registro de prueba y no veía el título solapado sobre
//! el membrete, la banda más oscura ni los nombres partidos en dos
//! renglones (comparación registro v0.43, 2026-12-05). Este módulo mira
//! la IMAGEN: renderiza el .docx con LibreOffice y el PDF original
//! con pdftoppm (eso lo hace el binario `vera-ojos`, no este módulo)
//! y compara los píxeles, por página y por zona, para decir DÓNDE
//! está el desajuste.
//!
//! Diseño (general, para cualquier PDF; nada aquí sabe qué es el
//! registro):
//! - Comparación por zonas: la página se parte en una rejilla
//!   (filas × columnas) y cada zona da su diferencia media y su
//!   fracción de píxeles que difieren. Un solo número global
//!   escondería dónde está el problema; la rejilla lo localiza.
//! - Banda de encabezado: se DETECTA en el render del PDF (el gris
//!   medio dominante en el 12% superior de la página — no una
//!   coordenada fija — con su caja robusta) y se mide el mismo
//!   rectángulo en el render del Word: si sale más oscuro/claro, o
//!   si aparece tinta nueva sobre la banda (un título que cae encima
//!   del membrete), se señala.
//! - Renglones partidos: proyección vertical de tinta en el cuerpo
//!   de la página (por debajo del 25% superior, donde viven título y
//!   encabezado). En una tabla normal los renglones caen con un paso
//!   regular de inicio a inicio; un nombre partido en dos renglones
//!   deja DOS bandas de tinta cuyo paso de inicio es el interlineado
//!   (~25 px a 100 ppp) en vez del paso de fila (~30 px). Se cuenta
//!   el exceso de pasos cortos del Word frente al PDF, agregado
//!   sobre las páginas muestreadas (una página suelta puede tener
//!   pocas filas: la p. 2 del Word, con solo 4 renglones, no dice
//!   nada por sí sola). Y desde v0.47 el exceso de pasos solo avisa
//!   si `pdftotext` confirma más renglones en el Word (> 5%): en
//!   prosa los pasos cortos solos son ruido.
//! - Zona superior: el 25% superior de la página (membrete + título
//!   + encabezado de tabla) se compara por píxeles entre los dos
//!   renders. Ahí viven el título solapado, la banda oscura y el
//!   membrete que falta en las páginas de desbordo: tres defectos
//!   distintos con la misma firma (la zona superior difiere). Dos
//!   medidas la afinan: «negro nuevo» (píxeles blancos en el PDF
//!   que salen negros en el Word: el fondo transparente que se
//!   vuelve negro) y «tinta nueva» (tinta nueva sobre el contenido
//!   de tono medio del membrete: el título impreso encima). Y desde
//!   v0.46 la zona solo avisa si difieren el GRIS y la TINTA: el
//!   gris solo contaba como defecto un fondo desplazado en vertical
//!   (la cabecera de la tabla 29 pt más abajo en el Word del
//!   registro: gris ~20% con la tinta en 4,4%, el membrete
//!   pixel-idéntico), mientras que un defecto real crea o quita
//!   tinta. La rejilla de la página 1 no llevaba esta segunda
//!   condición: en el cuerpo la tinta fina hace que su XOR sea tan
//!   sensible al desplazamiento como el gris, y callarla exigiría
//!   alineación local por zona (residual, fuera de presupuesto).
//!   Desde v0.48 la rejilla sí lleva una segunda condición, pero
//!   GLOBAL, no por zona: un único desplazamiento vertical para
//!   toda la página (el que minimiza la diferencia de la página
//!   entera) explica las zonas que son un desplazamiento
//!   sistemático (el membrete del registro de prueba 42 pt más abajo, la
//!   evolución 16 pt más arriba) sin callar el desorden local: el
//!   ajuste global no lo arrastra una cabecera descolocada, como
//!   hacía la búsqueda de dy por zona (v0.47).
//! - Repaginación: si el Word renderiza muchas más (o menos) páginas
//!   que el PDF, el contenido se ha desbordado; es un desajuste
//!   global, no por página.
//! - Overlay rojo/azul (la idea del usuario, 2026-12-03): píxel solo
//!   en el PDF en rojo, solo en el Word en azul, coincidente en gris.
//!   Sirve para ver el desajuste de un vistazo.
//!
//! Límites honestos:
//! - La comparación por zonas solo vale cuando las dos páginas
//!   llevan el MISMO contenido. Si el Word repagina (más páginas que
//!   el PDF), a partir de la página 2 el contenido del cuerpo se
//!   desplaza y comparar por índice enfrenta páginas distintas: el
//!   binario solo compara por zonas (rejilla) la página 1 (y lo
//!   dice). La ZONA SUPERIOR sí se compara en todas las páginas
//!   muestreadas: el membrete, el título y el encabezado se repiten
//!   en todas, así que su estructura no depende del desplazamiento
//!   del cuerpo. En documentos sin encabezado repetido (un libro),
//!   la zona superior de dos páginas distintas no es comparable: el
//!   informe avisa cuando hay repaginación.
//! - Los detectores de banda y de renglones NO necesitan alinear
//!   contenido: la banda se repite en todas las páginas y los
//!   renglones se cuentan dentro de cada render, así que valen en
//!   cualquier página muestreada.
//! - A 100 ppp un punto son ~1,39 px: las medidas son aproximadas
//!   (±1-2 niveles de gris por el antialiasing y el JPEG). Los
//!   umbrales están puestos con ese margen (ver las consts).
//! - Este módulo es PURO (no llama a LibreOffice ni a pdftoppm, no
//!   toca disco): recibe imágenes en gris y devuelve medidas. El
//!   render y la orquestación viven en `src/bin/vera_ojos.rs`, para
//!   no tocar el flujo de conversión.
//!
//! Umbrales (calibrados con el registro de prueba v0.43, 2026-12-05, corrida
//! real de `vera-ojos` sobre las 9 páginas muestreadas; ver los
//! tests y el informe de la entrega):
//! - Zona superior: difiere 45,8% (p. 1), 22,7% (p. 2, desbordo),
//!   35,4–36,5% (pp. 107–740); 0,0% en el control PDF-PDF.
//!   Umbral de aviso: > 15% de gris Y > 8% de tinta (v0.47, doble
//!   condición; antes 10%: el techo benigno es 6,0% y el defecto
//!   más bajo 11,3%). Registro v0.45: gris 19,8–20,2% con tinta 4,4% en
//!   las páginas normales (no avisa) y gris 35,3% con tinta 15,3%
//!   en la p. 1 (avisa: el membrete va 42 pt más abajo).
//! - Negro nuevo: 16,5% (p. 1), 16,7–17,4% (pp. 107–740),
//!   1,1% (p. 2, texto del encabezado de tabla); 0,0% en el
//!   control. Umbral: negro nuevo SÓLIDO > 1% (v0.47; antes la
//!   fracción total > 5%: el ruido benigno llega a 5,2% — títulos
//!   en negrita sustituta en evolución — y el caso a cazar, Cosmos
//!   p. 34, es 4,7%, así que la fracción total no los separa; la
//!   solidez sí: defecto 9,6–12,9%, figuras 3,2–4,7%, benigno
//!   ≤0,59%).
//! - Tinta nueva sobre el membrete: 2,1–3,8% (pp. 107–740),
//!   2,9% (p. 2, texto del encabezado sobre el hueco del
//!   membrete); en la p. 1 no se mide (la banda está desplazada
//!   42 pt: la guarda de alineación la salta); 0,0% en el control.
//!   Umbral: > 1%.
//! - Banda (tira gris): 141 en el PDF y 136–137 en el Word en este
//!   render de LibreOffice (NO reproduce el 73 de la comparación
//!   v0.43: ver el informe). Umbral de aviso: |Δ| > 25.
//! - Renglones partidos (pasos cortos de inicio): el PDF trae 0 en
//!   las 9 páginas muestreadas; el Word trae 56 en total (6 en la
//!   p. 1, 7–10 por página completa, 0 en la p. 2 de desbordo y 0
//!   en la p. 740). Umbral agregado: exceso ≥ 3 pasos cortos Y
//!   `pdftotext` con > 5% más de renglones (v0.47: los pasos solos
//!   son ruido en prosa y oscilan entre renders).
//! - Renglones de texto (pdftotext): 84.284 en el PDF → 92.262 en
//!   el Word (+9,5%). Umbral: > 5%.
//! - Repaginación: 1.014 páginas frente a 740 (+37%). Umbral:
//!   fuera de [0,90; 1,10].

/// Imagen en escala de grises (un byte por píxel, 0 = negro).
#[derive(Debug, Clone)]
pub struct ImagenGris {
    pub ancho: u32,
    pub alto: u32,
    /// `alto` filas de `ancho` píxeles, y hacia abajo.
    pub datos: Vec<u8>,
}

impl ImagenGris {
    /// Construye desde bytes PNG/JPEG (lo que devuelve pdftoppm o
    /// LibreOffice). Cualquier formato que lea el crate `image`.
    /// El gris es luma Rec. 601 (0,299 R + 0,587 G + 0,114 B, la
    /// misma que usa PIL): NO el `to_luma8` del crate (Rec. 709).
    /// La diferencia importa: el logo rojo del membrete da 54 en
    /// 709 (< 60, «negro») y 76 en 601 (tono medio). Todos los
    /// umbrales (tinta 60–200, negro < 60, tinta oscura < 128) se
    /// calibraron con PIL/601; medir en 709 los desplaza (misma
    /// página 1 del registro de prueba: tinta 3,1% en 709 frente a 0,6% en
    /// 601, negro nuevo 3,8% frente a 2,0%) y los avisos dejan de
    /// corresponder a la calibración.
    pub fn desde_bytes(bytes: &[u8]) -> Result<ImagenGris, String> {
        let img = image::load_from_memory(bytes).map_err(|e| format!("no se pudo leer la imagen: {}", e))?;
        let rgb = img.to_rgb8();
        let (ancho, alto) = rgb.dimensions();
        let mut datos = Vec::with_capacity((ancho * alto) as usize);
        for p in rgb.pixels() {
            let r = p[0] as u32;
            let g = p[1] as u32;
            let b = p[2] as u32;
            datos.push(((r * 299 + g * 587 + b * 114 + 500) / 1000) as u8);
        }
        Ok(ImagenGris { ancho, alto, datos })
    }

    /// Construye desde datos en gris ya conocidos (tests y renders
    /// propios). `datos` debe tener `ancho * alto` bytes.
    pub fn desde_luma(ancho: u32, alto: u32, datos: Vec<u8>) -> ImagenGris {
        debug_assert_eq!(datos.len(), (ancho * alto) as usize);
        ImagenGris { ancho, alto, datos }
    }

    /// Gris del píxel (x, y); fuera de la imagen devuelve blanco.
    pub fn gris(&self, x: u32, y: u32) -> u8 {
        if x >= self.ancho || y >= self.alto {
            return 255;
        }
        self.datos[(y * self.ancho + x) as usize]
    }

    /// Reescala a otro tamaño (interpolación bilineal del crate
    /// `image`): solo para igualar dos renders de distinto tamaño de
    /// página antes de comparar por zonas. Se anota en el informe
    /// cuando se usa, porque el reescalado suaviza las diferencias.
    pub fn reescalar_a(&self, ancho: u32, alto: u32) -> ImagenGris {
        if ancho == self.ancho && alto == self.alto {
            return self.clone();
        }
        let base: image::GrayImage =
            image::ImageBuffer::from_raw(self.ancho, self.alto, self.datos.clone())
                .expect("datos de tamaño ancho*alto");
        let escalada =
            image::imageops::resize(&base, ancho, alto, image::imageops::FilterType::Triangle);
        let (a, h) = escalada.dimensions();
        ImagenGris {
            ancho: a,
            alto: h,
            datos: escalada.into_raw(),
        }
    }
}

/// Rectángulo de la banda de encabezado detectada en el render del
/// PDF, con su gris de referencia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Banda {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
    /// Gris modal de la banda en el PDF (0..255).
    pub gris: u8,
}

/// Fracción superior de la página donde se busca la banda (el
/// membrete vive arriba). 0,12 = 12% superior: la banda del registro de prueba
/// está en el 5,5–8,6% y la fila de encabezado de la tabla (gris 191)
/// empieza en el 16%: con un 20% el detector se quedaba con el
/// encabezado de la tabla en vez de con la banda.
pub const BANDA_FRACCION_ALTO: f32 = 0.12;
/// La banda debe cubrir al menos este 10% del ancho de la página y
/// este 1% de su alto para tomarse en serio (un logo pequeño no es
/// una banda).
pub const BANDA_MIN_ANCHO_FRACCION: f32 = 0.10;
pub const BANDA_MIN_ALTO_FRACCION: f32 = 0.01;
/// Gris «medio»: ni blanco de papel ni tinta negra. La banda del
/// registro es 142; el negro del logo es ~75 y el texto ~0.
pub const GRIS_MEDIO_MIN: u8 = 90;
pub const GRIS_MEDIO_MAX: u8 = 220;
/// Tolerancia al agrupar píxeles alrededor del gris modal.
pub const BANDA_TOLERANCIA_GRIS: i32 = 12;

/// Detecta la banda de encabezado en el render del PDF: el gris
/// medio dominante en el 12% superior de la página, y su caja
/// envolvente. Devuelve None si no hay un gris medio dominante
/// (página sin banda: no es un error, solo no hay nada que medir).
///
/// El gris de una banda JPEG no es un solo valor (la del registro de prueba se
/// reparte en 122–155 por el JPEG): el centro se elige por la masa
/// de la ventana ±12 con más píxeles, deshaciendo el empate con el
/// valor individual más frecuente (sin desempate, una banda plana
/// de 142 daba 130: cualquier centro a ±12 cubre la misma masa).
/// La caja es robusta: primera/última fila (y columna) con al menos
/// el 10% de la fila (columna) más densa, para que unos píxeles
/// sueltos del logo no estiren la caja. El gris de la banda es la
/// mediana de los grises medios dentro de la caja (141 en el
/// registro, no el centro de la ventana).
///
/// `gris_min` es el gris medio más oscuro que cuenta como banda
/// (90 en el lado PDF; 40 en el lado Word, para cazar también una
/// banda oscurecida: la del registro de prueba baja a 73 cuando se oscurece).
pub fn detectar_banda(img: &ImagenGris) -> Option<Banda> {
    detectar_banda_gris_min(img, GRIS_MEDIO_MIN)
}

/// Detecta la banda con un mínimo de gris dado (ver
/// `detectar_banda`).
pub fn detectar_banda_gris_min(img: &ImagenGris, gris_min: u8) -> Option<Banda> {
    let alto_busca = ((img.alto as f32) * BANDA_FRACCION_ALTO) as u32;
    if alto_busca < 4 || img.ancho < 10 {
        return None;
    }
    // Histograma de grises medios en la franja superior, con paso 2
    // en x para no contar 4 veces lo mismo a 100 ppp.
    let mut hist = [0u32; 256];
    for y in 0..alto_busca {
        for x in (0..img.ancho).step_by(2) {
            let g = img.gris(x, y);
            if (gris_min..=GRIS_MEDIO_MAX).contains(&g) {
                hist[g as usize] += 1;
            }
        }
    }
    // Centro de la ventana ±12 con más masa; desempate por el valor
    // individual más frecuente.
    let masa_ventana = |g: i32| -> u32 {
        let mut m = 0u32;
        for v in (g - BANDA_TOLERANCIA_GRIS)..=(g + BANDA_TOLERANCIA_GRIS) {
            if (0..=255).contains(&v) {
                m += hist[v as usize];
            }
        }
        m
    };
    let mut mejor_gris = 0i32;
    let mut mejor_clave = (0u32, 0u32);
    for g in gris_min..=GRIS_MEDIO_MAX {
        let clave = (masa_ventana(g as i32), hist[g as usize]);
        if clave > mejor_clave {
            mejor_clave = clave;
            mejor_gris = g as i32;
        }
    }
    // La banda tiene que ser una masa, no unos píxeles sueltos: al
    // menos el 2% de la franja superior en gris medio (se cuenta la
    // ventana ±12 alrededor del centro: el JPEG reparte la banda en
    // varios grises vecinos).
    let area_franja = alto_busca * img.ancho / 2;
    if mejor_clave.0 * 50 < area_franja {
        return None;
    }
    // Caja robusta: por fila y por columna, cuántos píxeles de la
    // banda hay; el borde es la primera/última con al menos el 10%
    // de la más densa.
    let es_banda = |g: u8| (g as i32 - mejor_gris).abs() <= BANDA_TOLERANCIA_GRIS;
    let mut por_fila = vec![0u32; alto_busca as usize];
    let mut por_col = vec![0u32; img.ancho as usize];
    for y in 0..alto_busca {
        for x in (0..img.ancho).step_by(2) {
            if es_banda(img.gris(x, y)) {
                por_fila[y as usize] += 1;
                por_col[x as usize] += 1;
            }
        }
    }
    let max_fila = por_fila.iter().max().copied().unwrap_or(0);
    let max_col = por_col.iter().max().copied().unwrap_or(0);
    if max_fila == 0 || max_col == 0 {
        return None;
    }
    let umbral_fila = (max_fila + 9) / 10;
    let umbral_col = (max_col + 9) / 10;
    let y0 = por_fila
        .iter()
        .position(|&n| n >= umbral_fila)
        .unwrap_or(0) as u32;
    let y1 = por_fila
        .iter()
        .rposition(|&n| n >= umbral_fila)
        .unwrap_or(0) as u32;
    let x0 = por_col.iter().position(|&n| n >= umbral_col).unwrap_or(0) as u32;
    let x1 = por_col
        .iter()
        .rposition(|&n| n >= umbral_col)
        .unwrap_or(0) as u32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let ancho = x1 - x0;
    let alto = y1 - y0;
    if (ancho as f32) < BANDA_MIN_ANCHO_FRACCION * img.ancho as f32
        || (alto as f32) < BANDA_MIN_ALTO_FRACCION * img.alto as f32
    {
        return None;
    }
    // Gris de la banda: mediana de los grises medios dentro de la
    // caja (robusta al texto y al logo que caigan dentro).
    let mut hist_caja = [0u32; 256];
    let mut total = 0u32;
    for y in y0..=y1 {
        for x in (x0..=x1).step_by(2) {
            let g = img.gris(x, y);
            if (gris_min..=GRIS_MEDIO_MAX).contains(&g) {
                hist_caja[g as usize] += 1;
                total += 1;
            }
        }
    }
    if total == 0 {
        return None;
    }
    let mut acumulado = 0u32;
    let mut mediana = mejor_gris as u8;
    for g in gris_min..=GRIS_MEDIO_MAX {
        acumulado += hist_caja[g as usize];
        if acumulado * 2 >= total {
            mediana = g;
            break;
        }
    }
    Some(Banda {
        x0,
        y0,
        x1,
        y1,
        gris: mediana,
    })
}

/// Gris mediano de un rectángulo (robusto al texto y al logo que
/// caigan dentro: la mediana es la banda, no la tinta).
pub fn gris_mediano_en(img: &ImagenGris, x0: u32, y0: u32, x1: u32, y1: u32) -> u8 {
    let mut hist = [0u32; 256];
    let mut total = 0u32;
    for y in y0..=y1.min(img.alto - 1) {
        for x in (x0..=x1.min(img.ancho - 1)).step_by(2) {
            hist[img.gris(x, y) as usize] += 1;
            total += 1;
        }
    }
    if total == 0 {
        return 255;
    }
    let mut acumulado = 0u32;
    for g in 0..=255 {
        acumulado += hist[g];
        if acumulado * 2 >= total {
            return g as u8;
        }
    }
    255
}

/// Diferencia de gris de la banda entre los dos renders que avisa.
/// Calibrado: registro 141 (PDF) frente a 136–137 (Word) en este
/// render de LibreOffice (el 73 de la comparación v0.43 no se
/// reproduce aquí: ver el informe de la entrega).
pub const UMBRAL_BANDA_GRIS: i32 = 25;

/// Diferencia de gris de la banda (Word − PDF, en valor absoluto)
/// midiendo el mismo rectángulo en los dos renders.
pub fn diferencia_banda(pdf: &ImagenGris, docx: &ImagenGris, banda: &Banda) -> i32 {
    let g_pdf = gris_mediano_en(pdf, banda.x0, banda.y0, banda.x1, banda.y1);
    let g_docx = gris_mediano_en(docx, banda.x0, banda.y0, banda.x1, banda.y1);
    (g_docx as i32 - g_pdf as i32).abs()
}

/// Fracción superior de la página que es «zona superior» (membrete
/// + título + encabezado de tabla). 0,25 = 25% superior.
pub const ZONA_SUPERIOR_FRACCION: f32 = 0.25;
/// Fracción de píxeles de la zona superior que difieren (>40
/// niveles) para señalarla. Calibrado: 45,6% (p. 1), 22,8% (p. 2),
/// 36,2% (p. 138), 35,6% (p. 517); 0,0% en el control PDF-PDF.
/// En v0.46 es solo LA MITAD de la condición: la zona también tiene
/// que diferir en tinta (ver UMBRAL_TINTA_ZONA_SUPERIOR). Sin la
/// segunda condición, el registro de prueba v0.45 daba ~20% en TODAS las páginas
/// por un desplazamiento vertical benigno (la cabecera de la tabla
/// 29 pt más abajo en el Word; el membrete es pixel-idéntico).
pub const UMBRAL_ZONA_SUPERIOR: f32 = 0.15;
/// Fracción de píxeles de la zona superior cuya tinta difiere
/// (oscuro <128 en un lado y no en el otro) para que la diferencia
/// de gris de la zona avise. Segunda mitad de la condición de la
/// zona superior (v0.46): un contenido desplazado en vertical
/// conserva su tinta y solo mueve su fondo gris; un defecto real
/// (título encima, fondo vuelto negro, membrete ausente) crea o
/// quita tinta. Calibrado: registro v0.45, 4,4% en las páginas
/// normales (cabecera 29 pt más abajo, sin defecto) y 15,3% en la
/// p. 1 (membrete 42 pt más abajo + cabecera 78 pt más abajo, un
/// desplazamiento real que sigue avisando); el registro de prueba v0.43 trae
/// 14,7–17,7% solo de negro nuevo (tinta que aparece), así que
/// queda por encima con margen.
/// Umbral v0.47: 8% (antes 10%): el techo benigno medido en TODAS
/// las páginas de los 4 documentos es 6,0% (la boleta pp. 9–12, con
/// gris 19,5% > 15%) y el defecto más bajo es 11,3% (registro v0.43
/// p. 2, re-medido 2026-12-06); el 8% queda centrado en el hueco
/// [6,0 … 11,3] con 2,0 pt de margen por abajo y 3,3 por arriba.
/// A 10% el margen del defecto era solo 1,3 pt y los renders
/// oscilan ±2 pt entre corridas (Cosmos p. 2: negro 12,5%→16,5%).
pub const UMBRAL_TINTA_ZONA_SUPERIOR: f32 = 0.08;
/// Fracción de píxeles de la zona superior que son «negro nuevo
/// sólido» (blancos en el PDF, negros en el Word, y en bloque
/// macizo: sobreviven a una erosión 5×5, ver
/// `fraccion_negro_nuevo_solido`) para señalarla.
/// La fracción TOTAL de negro nuevo ya no decide sola (v0.47):
/// medida en TODAS las páginas de los 4 documentos, el ruido
/// benigno llega a 5,2% (evolución p. 21: el título sale en
/// negrita sustituta y reenvuelto a dos líneas — verificado a ojo:
/// el mismo título, solo más grueso; pp. 15/16/19: 4,9–5,0%) y el
/// caso a cazar (Cosmos p. 34, docx v0.45: figura oscura desplazada
/// por la repaginación, 4,7–4,8% en dos corridas) queda DENTRO del
/// ruido: ningún umbral sobre la fracción total los separa, y el
/// 5% vigente ya da falsos positivos en evolución (pp. 16 y 21)
/// cuando se muestrean. Dos discriminadores baratos tampoco
/// separan (lejos-de-tinta: 4,45% caso frente a 4,43% benigno;
/// concentración en rejilla 2×4: 17,15% frente a 17,80%): el
/// título reenvuelto cae sobre blanco lejos de la tinta del PDF,
/// igual que la figura. Lo que sí separa es la SOLIDEZ: un fondo
/// o una figura nuevos son un bloque macizo y las letras, trazos
/// finos que la erosión borra. Calibrado (fracción de zona
/// sólida): defecto real 9,6–12,9% (registro v0.43, fondo del
/// membrete vuelto negro, pp. 1/107/212); figuras desplazadas
/// 3,2% (Cosmos p. 34), 3,5% (p. 2), 4,7% (p. 67); benigno máx.
/// 0,59% (el documento D p. 6, todas las páginas), 0,0% en la boleta.
/// Umbral: > 1% (márgenes 0,41 / 2,16 en el hueco [0,59 … 3,16]).
pub const UMBRAL_NEGRO_NUEVO_SOLIDO: f32 = 0.01;
/// Fracción de los píxeles de tono medio del membrete (gris 60–200
/// en el PDF) que salen con tinta nueva oscura en el Word para
/// señalarla. Calibrado: 34,0% (p. 1, el fondo negro cubre la
/// tira), 4,1% (p. 138, el título sobre el logo), 3,4% (p. 517),
/// 3,1% (p. 2); 0,0% en el control.
pub const UMBRAL_TINTA_NUEVA: f32 = 0.01;

/// Fracción de píxeles de la zona superior (25% superior) con
/// |Δ| > UMBRAL_DIFERENCIA_ZONA entre los dos renders.
pub fn diferencia_zona_superior(pdf: &ImagenGris, docx: &ImagenGris) -> f32 {
    let y_hasta = ((pdf.alto as f32) * ZONA_SUPERIOR_FRACCION) as u32;
    let y_hasta = y_hasta.min(pdf.alto).min(docx.alto);
    let mut difieren = 0u64;
    let mut total = 0u64;
    for y in (0..y_hasta).step_by(2) {
        for x in (0..pdf.ancho.min(docx.ancho)).step_by(2) {
            let d = (pdf.gris(x, y) as i32 - docx.gris(x, y) as i32).abs();
            if d > UMBRAL_DIFERENCIA_ZONA {
                difieren += 1;
            }
            total += 1;
        }
    }
    if total == 0 {
        0.0
    } else {
        difieren as f32 / total as f32
    }
}

/// Fracción de píxeles de la zona superior cuya TINTA difiere:
/// oscuro (< 128) en un render y no en el otro. Es la segunda
/// mitad de la condición de la zona superior (v0.46): el gris solo
/// mide fondos y la tinta mide contenido. Un fondo gris desplazado
/// en vertical (la cabecera de la tabla 29 pt más abajo: gris 20%,
/// tinta 4,4%) no es un defecto; tinta que aparece o desaparece
/// (título encima, fondo vuelto negro, membrete ausente) sí lo es.
pub fn diferencia_tinta_zona_superior(pdf: &ImagenGris, docx: &ImagenGris) -> f32 {
    let y_hasta = ((pdf.alto as f32) * ZONA_SUPERIOR_FRACCION) as u32;
    let y_hasta = y_hasta.min(pdf.alto).min(docx.alto);
    let mut difieren = 0u64;
    let mut total = 0u64;
    for y in (0..y_hasta).step_by(2) {
        for x in (0..pdf.ancho.min(docx.ancho)).step_by(2) {
            let tinta_pdf = pdf.gris(x, y) < UMBRAL_TINTA_OSCURA;
            let tinta_docx = docx.gris(x, y) < UMBRAL_TINTA_OSCURA;
            if tinta_pdf != tinta_docx {
                difieren += 1;
            }
            total += 1;
        }
    }
    if total == 0 {
        0.0
    } else {
        difieren as f32 / total as f32
    }
}

/// Fracción de píxeles de la zona superior que son «negro nuevo»:
/// blancos en el PDF (> 200) y negros en el Word (< 60). Es la
/// firma del fondo transparente que se vuelve negro (la SMask no
/// compuesta): el contorno del membrete, blanco en el PDF, sale
/// negro en el Word.
pub fn fraccion_negro_nuevo(pdf: &ImagenGris, docx: &ImagenGris) -> f32 {
    let y_hasta = ((pdf.alto as f32) * ZONA_SUPERIOR_FRACCION) as u32;
    let y_hasta = y_hasta.min(pdf.alto).min(docx.alto);
    let mut nuevos = 0u64;
    let mut total = 0u64;
    for y in (0..y_hasta).step_by(2) {
        for x in (0..pdf.ancho.min(docx.ancho)).step_by(2) {
            total += 1;
            if pdf.gris(x, y) > 200 && docx.gris(x, y) < 60 {
                nuevos += 1;
            }
        }
    }
    if total == 0 {
        0.0
    } else {
        nuevos as f32 / total as f32
    }
}

/// Fracción de píxeles de la zona superior que son «negro nuevo
/// sólido»: negro nuevo (`fraccion_negro_nuevo`) que además forma
/// un bloque macizo — sobrevive a una erosión 5×5 sobre la misma
/// rejilla muestreada (cada 2 px). Regla general: un fondo o una
/// figura oscuros que aparecen donde el PDF es blanco son un bloque
/// macizo de ~10 px o más, y las letras en negrita sustituta son
/// trazos finos que la erosión borra (sus píxeles tienen blanco a
/// 2 muestras de distancia). Los bordes de la zona replican el
/// píxel del borde (como el filtro mínimo de PIL con el que se
/// calibró): un bloque que toca el borde no pierde su interior.
/// Devuelve la fracción sobre TODA la zona muestreada (mismo
/// denominador que `fraccion_negro_nuevo`), no sobre el negro.
pub fn fraccion_negro_nuevo_solido(pdf: &ImagenGris, docx: &ImagenGris) -> f32 {
    let y_hasta = ((pdf.alto as f32) * ZONA_SUPERIOR_FRACCION) as u32;
    let y_hasta = y_hasta.min(pdf.alto).min(docx.alto);
    let ancho = pdf.ancho.min(docx.ancho);
    let nx = (ancho as usize + 1) / 2;
    let ny = (y_hasta as usize + 1) / 2;
    if nx == 0 || ny == 0 {
        return 0.0;
    }
    // Máscara de negro nuevo sobre la rejilla muestreada.
    let mut mascara = vec![false; nx * ny];
    for sy in 0..ny {
        for sx in 0..nx {
            let x = (sx * 2) as u32;
            let y = (sy * 2) as u32;
            mascara[sy * nx + sx] = pdf.gris(x, y) > 200 && docx.gris(x, y) < 60;
        }
    }
    // Erosión 5×5 (radio 2 muestras ≈ 4 px reales): sobrevive el
    // píxel cuyos 25 vecinos son todos negro nuevo. Los bordes
    // replican el píxel del borde.
    let mut solidos = 0u64;
    for sy in 0..ny {
        for sx in 0..nx {
            if !mascara[sy * nx + sx] {
                continue;
            }
            let mut macizo = true;
            'vecinos: for dy in -2i32..=2 {
                let vy = (sy as i32 + dy).clamp(0, ny as i32 - 1) as usize;
                for dx in -2i32..=2 {
                    let vx = (sx as i32 + dx).clamp(0, nx as i32 - 1) as usize;
                    if !mascara[vy * nx + vx] {
                        macizo = false;
                        break 'vecinos;
                    }
                }
            }
            if macizo {
                solidos += 1;
            }
        }
    }
    solidos as f32 / (nx * ny) as f32
}

/// Fracción de los píxeles de tono medio del membrete (gris 60–200
/// en el PDF: la tira gris, el logo) que salen con tinta nueva
/// oscura (< 60) en el Word. Es la firma del título impreso encima
/// del membrete (y, en las páginas de desbordo, del encabezado de
/// tabla sobre el hueco del membrete que falta). El fondo negro
/// nuevo no entra aquí: el PDF ahí es blanco, no tono medio.
pub fn fraccion_tinta_nueva(pdf: &ImagenGris, docx: &ImagenGris) -> f32 {
    let y_hasta = ((pdf.alto as f32) * ZONA_SUPERIOR_FRACCION) as u32;
    let y_hasta = y_hasta.min(pdf.alto).min(docx.alto);
    let mut nuevos = 0u64;
    let mut base = 0u64;
    for y in (0..y_hasta).step_by(2) {
        for x in (0..pdf.ancho.min(docx.ancho)).step_by(2) {
            let g = pdf.gris(x, y);
            if (60..=200).contains(&g) {
                base += 1;
                if docx.gris(x, y) < 60 {
                    nuevos += 1;
                }
            }
        }
    }
    if base == 0 {
        0.0
    } else {
        nuevos as f32 / base as f32
    }
}

/// Fila con tinta: píxel oscuro (< 128). La proyección se muestrea
/// cada 2 px en x: una fila de tabla cruza toda la página y da
/// decenas de muestras; una mota suelta, casi ninguna.
pub const UMBRAL_TINTA_OSCURA: u8 = 128;
/// Mínimo de muestras oscuras en una fila para contarla con tinta.
pub const MIN_MUESTRAS_TINTA_FILA: u32 = 4;
/// Altura mínima de una banda de tinta para contarla como renglón
/// (px): una regla horizontal o un subrayado dejan bandas de 1–2 px
/// que partían el hueco entre renglones y se contaban como dobles
/// en el PDF (2 falsos por página en el registro de prueba). Un renglón de
/// texto mide ≥8 px incluso a 72 ppp (6 pt).
pub const ALTURA_MINIMA_BANDA: u32 = 4;

/// Bandas de tinta (renglones) entre las alturas `y0` e `y1` (en
/// píxeles, y hacia abajo): tramos consecutivos de filas con tinta.
/// Devuelve (primera_fila, última_fila) por banda, en orden.
pub fn bandas_tinta(img: &ImagenGris, y0: u32, y1: u32) -> Vec<(u32, u32)> {
    let y1 = y1.min(img.alto.saturating_sub(1));
    let mut bandas: Vec<(u32, u32)> = Vec::new();
    let mut inicio: Option<u32> = None;
    for y in y0..=y1 {
        let mut oscuras = 0u32;
        for x in (0..img.ancho).step_by(2) {
            if img.gris(x, y) < UMBRAL_TINTA_OSCURA {
                oscuras += 1;
            }
        }
        let con_tinta = oscuras >= MIN_MUESTRAS_TINTA_FILA;
        match (inicio, con_tinta) {
            (None, true) => inicio = Some(y),
            (Some(a), false) => {
                bandas.push((a, y - 1));
                inicio = None;
            }
            _ => {}
        }
    }
    if let Some(a) = inicio {
        bandas.push((a, y1));
    }
    // Solo renglones de texto: fuera las reglas y subrayados
    // (bandas de 1–3 px) que falseaban el conteo de dobles.
    bandas.retain(|&(a, b)| b + 1 - a >= ALTURA_MINIMA_BANDA);
    bandas
}

/// Fracción superior de la página que se salta al contar renglones
/// (título y encabezado de tabla viven arriba; el cuerpo empieza
/// debajo). 0,25 = se analiza desde el 25% de la altura.
pub const CUERPO_DESDE_FRACCION: f32 = 0.25;
/// Exceso de pasos cortos agregado (sobre las páginas muestreadas)
/// que avisa. Calibrado: registro PDF 0 en las pp. 1, 2, 100 y 370;
/// Word 8 (p. 1), 9 (p. 138), 11 (p. 517), 2 (p. 1014, última).
pub const UMBRAL_EXCESO_DOBLES: usize = 3;
/// Un paso de inicio a inicio es «corto» (renglón partido) si es
/// menor que esta fracción del paso modal. Calibrado: el
/// interlineado dentro de un renglón partido es ~25 px a 100 ppp
/// y el paso de fila 27–30 px; los pasos normales varían ±1 px
/// del modal (≥0,93). En el registro de prueba v043 el modal del Word era 30
/// (25/30 = 0,83); en el v045 es 28 (25/28 = 0,89), así que el
/// 0,88 viejo dejaba fuera los partidos del v045 (0 detectados
/// con 25 pasos de 25 px en 3 páginas). El 0,90 queda entre el
/// 0,89 de los partidos y el 0,93 de la variación normal.
pub const UMBRAL_DOBLE_FRACCION_PASO: f32 = 0.90;

/// Medida de renglones de una página (para agregar entre páginas
/// muestreadas: una página suelta puede tener pocas filas).
#[derive(Debug, Clone, Copy, Default)]
pub struct MedidaRenglones {
    /// Bandas de tinta (renglones) en el cuerpo de la página.
    pub bandas: usize,
    /// Pasos cortos de inicio a inicio (renglones partidos).
    pub dobles: usize,
}

/// Mide los renglones del cuerpo de una página (desde el 25% de la
/// altura): cuántas bandas de tinta hay y cuántas son renglones
/// partidos.
pub fn medir_renglones(img: &ImagenGris) -> MedidaRenglones {
    let y0 = ((img.alto as f32) * CUERPO_DESDE_FRACCION) as u32;
    let bandas = bandas_tinta(img, y0, img.alto - 1);
    MedidaRenglones {
        bandas: bandas.len(),
        dobles: contar_dobles_renglones(&bandas),
    }
}

/// Compara las medidas de renglones del PDF y del Word agregadas
/// sobre las páginas muestreadas. Si el Word trae bastantes más
/// pasos cortos que el PDF, hay renglones partidos en dos al
/// renderizar. Regla general (v0.47): el exceso de pasos cortos
/// solo avisa cuando el conteo de renglones por `pdftotext`
/// (`exceso_lineas`, fracción de más) también supera su umbral
/// (`UMBRAL_EXCESO_LINEAS`): en prosa el interlineado varía y los
/// pasos cortos solos son ruido — Cosmos 33 frente a 6 y la boleta
/// 47 frente a 7 con `pdftotext` en −10,7% y −7,0% (cero partidos
/// reales), y el conteo de pasos oscila 12→33 entre renders del
/// mismo docx —, mientras que cuando un renglón se parte de verdad
/// los dos conteos crecen juntos (registro v0.43: 60 pasos cortos
/// frente a 0 y +9,5% de renglones por `pdftotext`, re-medido
/// 2026-12-06). Un defecto repartido y escaso (pocos partidos en
/// un documento largo) no llegaría al 5% de `pdftotext`, pero el
/// detector de pasos tampoco lo vería: 10 partidos en 740 páginas
/// dejan ~0 en 9 páginas muestreadas. Devuelve None si no hay
/// exceso confirmado.
pub fn comparar_renglones_muestreados(
    medidas_pdf: &[MedidaRenglones],
    medidas_docx: &[MedidaRenglones],
    exceso_lineas: f32,
) -> Option<DesajusteVisual> {
    let dobles_pdf: usize = medidas_pdf.iter().map(|m| m.dobles).sum();
    let dobles_docx: usize = medidas_docx.iter().map(|m| m.dobles).sum();
    let bandas_pdf: usize = medidas_pdf.iter().map(|m| m.bandas).sum();
    let bandas_docx: usize = medidas_docx.iter().map(|m| m.bandas).sum();
    if dobles_docx < dobles_pdf + UMBRAL_EXCESO_DOBLES {
        return None;
    }
    if exceso_lineas <= UMBRAL_EXCESO_LINEAS {
        return None;
    }
    Some(DesajusteVisual {
        pagina: 0,
        tipo: TipoDesajuste::RenglonesPartidos,
        region: format!(
            "cuerpo de {} páginas muestreadas",
            medidas_pdf.len().max(medidas_docx.len())
        ),
        detalle: format!(
            "{} renglones partidos (pasos cortos) en el Word frente a {} en el PDF ({} bandas en el Word, {} en el PDF; pdftotext confirma: {:+.1}% de renglones)",
            dobles_docx,
            dobles_pdf,
            bandas_docx,
            bandas_pdf,
            exceso_lineas * 100.0
        ),
    })
}

/// Cuenta los renglones partidos en una lista de bandas de tinta:
/// pasos de inicio a inicio menores que el 90% del paso modal.
/// En una tabla normal todos los renglones empiezan con el paso de
/// fila (27 px a 100 ppp en el PDF, 30 px en el Word); un renglón
/// partido en dos deja dos bandas cuyos inicios distan el
/// interlineado (~25 px en el Word), no el paso de fila. Cada
/// renglón partido aporta EXACTAMENTE un paso corto (el segundo
/// paso, de la segunda línea al renglón siguiente, vuelve a ser el
/// paso de fila: la fila partida es más alta). La regla vieja (por
/// huecos) no servía: el hueco dentro del partido (~7–9 px) y el
/// hueco entre renglones (~13 px) están demasiado cerca.
pub fn contar_dobles_renglones(bandas: &[(u32, u32)]) -> usize {
    if bandas.len() < 4 {
        return 0;
    }
    let pasos: Vec<u32> = bandas
        .windows(2)
        .map(|w| w[1].0.saturating_sub(w[0].0))
        .collect();
    // Paso modal: el paso de inicio más frecuente (el paso de fila).
    let mut hist: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    for &p in &pasos {
        *hist.entry(p).or_insert(0) += 1;
    }
    let paso = hist
        .iter()
        .max_by_key(|(_, &n)| n)
        .map(|(&p, _)| p)
        .unwrap_or(0);
    if paso < 10 {
        return 0;
    }
    // Comparación en coma flotante a propósito: con el umbral en
    // entero, (28 × 0,90) as u32 = 25 y el paso partido de 25 px
    // del registro de prueba v045 (25/28 = 0,89) quedaba fuera por el
    // truncamiento. En flotante, 25 < 25,2 sí cuenta.
    let umbral = paso as f32 * UMBRAL_DOBLE_FRACCION_PASO;
    pasos.iter().filter(|&&p| (p as f32) < umbral).count()
}

/// Diferencia de gris en un píxel que cuenta como «difiere» en la
/// comparación por zonas (por encima del ruido del JPEG y del
/// antialiasing, por debajo de un cambio real de tinta o de fondo).
pub const UMBRAL_DIFERENCIA_ZONA: i32 = 40;
/// Fracción de píxeles de una zona que difieren para señalarla.
pub const UMBRAL_FRACCION_ZONA: f32 = 0.15;

/// Diferencia relativa de tamaño de página (ancho o alto) a partir
/// de la cual la página 1 del Word ya no es la misma página que la
/// del PDF (v0.49): una diferencia de papel (carta frente a A4)
/// queda por debajo, y un cambio de formato real (la doble portada
/// de un libro frente a una portada suelta) queda muy por encima.
pub const UMBRAL_TAMANO_PAGINA_DISTINTO: f32 = 0.10;

/// Dos renders de la misma página a la misma resolución (píxeles =
/// tamaño físico) tienen otro tamaño de página si el ancho o el
/// alto difieren más de UMBRAL_TAMANO_PAGINA_DISTINTO en relativo
/// al render del PDF.
pub fn tamano_pagina_distinto(
    ancho_pdf: u32,
    alto_pdf: u32,
    ancho_docx: u32,
    alto_docx: u32,
) -> bool {
    if ancho_pdf == 0 || alto_pdf == 0 {
        return false;
    }
    let dw = (ancho_docx as f32 - ancho_pdf as f32).abs() / ancho_pdf as f32;
    let dh = (alto_docx as f32 - alto_pdf as f32).abs() / alto_pdf as f32;
    dw > UMBRAL_TAMANO_PAGINA_DISTINTO || dh > UMBRAL_TAMANO_PAGINA_DISTINTO
}

/// Una zona de la rejilla de comparación por zonas.
#[derive(Debug, Clone)]
pub struct ZonaDif {
    /// Fila y columna de la rejilla (0-based, desde arriba a la
    /// izquierda).
    pub fila: usize,
    pub col: usize,
    /// Diferencia media absoluta de gris en la zona (0..255).
    pub dif_media: f32,
    /// Fracción de píxeles con |Δ| > UMBRAL_DIFERENCIA_ZONA.
    pub frac_difiere: f32,
    /// Fracción de tinta (< 128) en cada lado: si una zona tiene
    /// tinta en el PDF y no en el Word (o al revés), algo se movió
    /// o se perdió ahí.
    pub tinta_pdf: f32,
    pub tinta_docx: f32,
}

/// Compara dos renders de la MISMA página por zonas (rejilla
/// `filas` × `cols`). Las imágenes deben tener el mismo tamaño (el
/// binario reescala el render del Word si hace falta y lo anota).
/// Solo vale cuando las dos páginas llevan el mismo contenido (ver
/// el encabezado del módulo).
pub fn comparar_zonas(
    pdf: &ImagenGris,
    docx: &ImagenGris,
    filas: usize,
    cols: usize,
) -> Vec<ZonaDif> {
    assert_eq!(pdf.ancho, docx.ancho, "los renders deben tener el mismo ancho");
    assert_eq!(pdf.alto, docx.alto, "los renders deben tener el mismo alto");
    let filas = filas.max(1);
    let cols = cols.max(1);
    let mut zonas = Vec::with_capacity(filas * cols);
    for f in 0..filas {
        let y0 = (pdf.alto as usize * f) / filas;
        let y1 = (pdf.alto as usize * (f + 1)) / filas;
        for c in 0..cols {
            let x0 = (pdf.ancho as usize * c) / cols;
            let x1 = (pdf.ancho as usize * (c + 1)) / cols;
            let mut suma_dif = 0u64;
            let mut difieren = 0u64;
            let mut tinta_pdf = 0u64;
            let mut tinta_docx = 0u64;
            let mut total = 0u64;
            for y in (y0..y1).step_by(2) {
                for x in (x0..x1).step_by(2) {
                    let a = pdf.gris(x as u32, y as u32) as i32;
                    let b = docx.gris(x as u32, y as u32) as i32;
                    let d = (a - b).abs();
                    suma_dif += d as u64;
                    if d > UMBRAL_DIFERENCIA_ZONA {
                        difieren += 1;
                    }
                    if a < UMBRAL_TINTA_OSCURA as i32 {
                        tinta_pdf += 1;
                    }
                    if b < UMBRAL_TINTA_OSCURA as i32 {
                        tinta_docx += 1;
                    }
                    total += 1;
                }
            }
            if total == 0 {
                continue;
            }
            zonas.push(ZonaDif {
                fila: f,
                col: c,
                dif_media: suma_dif as f32 / total as f32,
                frac_difiere: difieren as f32 / total as f32,
                tinta_pdf: tinta_pdf as f32 / total as f32,
                tinta_docx: tinta_docx as f32 / total as f32,
            });
        }
    }
    zonas
}

/// Tipo de desajuste visual que VERA con ojos puede señalar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoDesajuste {
    /// Título (u otro texto) impreso encima de la banda del
    /// membrete.
    TituloSobreMembrete,
    /// La banda del membrete sale más oscura o más clara que en el
    /// PDF.
    BandaMasOscura,
    /// Nombres (o renglones) partidos en dos dentro de la tabla.
    RenglonesPartidos,
    /// Una zona de la página difiere mucho entre los dos renders.
    ZonaDifiere,
    /// El Word renderiza muchas más (o menos) páginas que el PDF.
    Repaginacion,
    /// La página 1 del Word tiene otro tamaño que la del PDF: la
    /// rejilla no puede emparejar dos páginas distintas (v0.49).
    TamanoPaginaDistinto,
}

impl TipoDesajuste {
    pub fn nombre(&self) -> &'static str {
        match self {
            TipoDesajuste::TituloSobreMembrete => "título sobre el membrete",
            TipoDesajuste::BandaMasOscura => "banda del membrete más oscura/clara",
            TipoDesajuste::RenglonesPartidos => "renglones partidos en dos",
            TipoDesajuste::ZonaDifiere => "zona que difiere",
            TipoDesajuste::Repaginacion => "repaginación",
            TipoDesajuste::TamanoPaginaDistinto => "tamaño de página distinto",
        }
    }
}

/// Un desajuste visual con su página y su región.
#[derive(Debug, Clone)]
pub struct DesajusteVisual {
    /// Página del PDF (1-based). 0 = global (repaginación).
    pub pagina: u32,
    pub tipo: TipoDesajuste,
    /// Región en la página («banda y 67–105 pt», «cuerpo», «zona
    /// fila 0, col 1»...), en puntos cuando se conoce.
    pub region: String,
    /// Medición que lo demuestra («gris 141 → 136», «8 dobles
    /// frente a 0»...).
    pub detalle: String,
}

/// Analiza UNA página muestreada: el render del PDF y el del Word
/// (misma página por índice). La banda se repite en todas las
/// páginas y la zona superior (membrete + título + encabezado)
/// también, así que el índice no tiene que alinear el contenido
/// del cuerpo para estos detectores. `dpi` es la resolución de los
/// renders, para expresar las regiones en puntos. Devuelve los
/// desajustes de esa página (vacío = nada que señalar en ella).
/// Los renglones partidos NO van aquí: se agregan sobre las
/// páginas muestreadas (`comparar_renglones_muestreados`), porque
/// una página suelta puede tener pocas filas.
pub fn analizar_pagina(
    pdf: &ImagenGris,
    docx: &ImagenGris,
    pagina: u32,
    dpi: f32,
) -> Vec<DesajusteVisual> {
    let mut out: Vec<DesajusteVisual> = Vec::new();
    let px_a_pt = 72.0 / dpi;
    let region_superior = format!(
        "zona superior (0–{:.0} pt)",
        pdf.alto as f32 * ZONA_SUPERIOR_FRACCION * px_a_pt
    );
    // --- Banda del membrete (tira gris, detectada en el PDF) ---
    // La tira y la tinta nueva solo se comparan si la banda está en
    // el mismo sitio en el Word: se detecta también en el render del
    // Word (con el gris mínimo en 40, para cazar una banda
    // oscurecida) y se exige que su borde superior coincida a ±10 pt.
    // Si el Word la trae en otro sitio (p. 1 del registro de prueba: en línea,
    // 42 pt más abajo) o no la trae (p. 2, desbordo: no hay
    // membrete), la comparación por rectángulo no vale y se salta:
    // lo que haya que señalar en esa página lo señalan las medidas
    // de la zona superior, que no dependen de la posición de la banda.
    // (Sin esta guarda, la p. 1 daba un 44% de «tinta nueva» que no
    // era el título: era el fondo negro del membrete desplazado
    // cubriendo la posición de la tira del PDF.)
    let banda_alineada = match detectar_banda(pdf) {
        Some(banda) => match detectar_banda_gris_min(docx, 40) {
            Some(b_docx) => {
                let dy = (b_docx.y0 as f32 - banda.y0 as f32).abs() * px_a_pt;
                dy <= 10.0
            }
            None => false,
        },
        None => false,
    };
    if let Some(banda) = detectar_banda(pdf) {
        let region = format!(
            "banda x {:.0}–{:.0} pt, y {:.0}–{:.0} pt",
            banda.x0 as f32 * px_a_pt,
            banda.x1 as f32 * px_a_pt,
            banda.y0 as f32 * px_a_pt,
            banda.y1 as f32 * px_a_pt
        );
        let g_docx = gris_mediano_en(docx, banda.x0, banda.y0, banda.x1, banda.y1);
        if banda_alineada && g_docx <= 230 {
            let g_pdf = gris_mediano_en(pdf, banda.x0, banda.y0, banda.x1, banda.y1);
            let dif = (g_docx as i32 - g_pdf as i32).abs();
            if dif > UMBRAL_BANDA_GRIS {
                let sentido = if g_docx < g_pdf { "más oscura" } else { "más clara" };
                out.push(DesajusteVisual {
                    pagina,
                    tipo: TipoDesajuste::BandaMasOscura,
                    region,
                    detalle: format!(
                        "banda {}: gris {} en el PDF → {} en el Word (Δ {})",
                        sentido, g_pdf, g_docx, dif
                    ),
                });
            }
        }
    }
    // --- Zona superior: diferencia, negro nuevo y tinta nueva ---
    // Doble condición (v0.46): la zona avisa solo si difieren el
    // gris Y la tinta. El gris solo contaba también un fondo
    // desplazado en vertical (la cabecera de tabla 29 pt más abajo
    // en el Word: gris ~20%, tinta 4,4%) como si fuera un defecto.
    let dif_sup = diferencia_zona_superior(pdf, docx);
    let dif_tinta_sup = diferencia_tinta_zona_superior(pdf, docx);
    if dif_sup > UMBRAL_ZONA_SUPERIOR && dif_tinta_sup > UMBRAL_TINTA_ZONA_SUPERIOR {
        out.push(DesajusteVisual {
            pagina,
            tipo: TipoDesajuste::ZonaDifiere,
            region: region_superior.clone(),
            detalle: format!(
                "{:.1}% de los píxeles difieren >{} niveles entre los dos renders y {:.1}% de la tinta difiere (membrete, título o encabezado movidos, ausentes o repintados)",
                dif_sup * 100.0,
                UMBRAL_DIFERENCIA_ZONA,
                dif_tinta_sup * 100.0
            ),
        });
    }
    let negro = fraccion_negro_nuevo(pdf, docx);
    let negro_solido = fraccion_negro_nuevo_solido(pdf, docx);
    if negro_solido > UMBRAL_NEGRO_NUEVO_SOLIDO {
        out.push(DesajusteVisual {
            pagina,
            tipo: TipoDesajuste::BandaMasOscura,
            region: region_superior.clone(),
            detalle: format!(
                "{:.1}% de la zona superior es negro nuevo en bloque macizo (de {:.1}% de negro nuevo total: blanco en el PDF y negro en el Word; el fondo transparente del membrete se vuelve negro, o una figura oscura cae donde no estaba)",
                negro_solido * 100.0,
                negro * 100.0
            ),
        });
    }
    let tinta = fraccion_tinta_nueva(pdf, docx);
    if banda_alineada && tinta > UMBRAL_TINTA_NUEVA {
        out.push(DesajusteVisual {
            pagina,
            tipo: TipoDesajuste::TituloSobreMembrete,
            region: region_superior,
            detalle: format!(
                "{:.1}% del contenido de tono medio del membrete sale con tinta nueva oscura en el Word (texto impreso encima del membrete)",
                tinta * 100.0
            ),
        });
    }
    out
}

/// Desplazamiento vertical global máximo que se busca para explicar
/// las zonas de la rejilla (v0.48): ±90 pt, en píxeles según el dpi
/// del render. El registro p. 1 lleva el membrete 42 pt (+58 px a
/// 100 ppp) más abajo y la evolución p. 1 va 16 pt (−22 px) más
/// arriba; ±90 pt los cubre con margen sin llegar a una fila entera
/// de tabla en documentos normales.
pub const DESPLAZAMIENTO_GLOBAL_MAX_PT: f32 = 90.0;
/// Paso de la búsqueda del desplazamiento vertical global (px).
pub const DESPLAZAMIENTO_GLOBAL_PASO_PX: i32 = 2;

/// Fracción de píxeles del rectángulo (`x0..x1`, `y0..y1`) que
/// difieren entre el PDF y el Word leído `dy` píxeles más abajo
/// (dy negativo: más arriba), muestreo paso 2 como `comparar_zonas`.
/// Devuelve (frac_gris, frac_tinta): la primera con |Δ| >
/// UMBRAL_DIFERENCIA_ZONA y la segunda con la tinta (<
/// UMBRAL_TINTA_OSCURA) en un solo lado. Las filas que caen fuera
/// del render del Word cuentan como diferentes (sin recorte al
/// borde: el recorte fabricaba acuerdo falso en las filas vacías
/// del borde, v0.48).
pub fn diferencia_con_desplazamiento(
    pdf: &ImagenGris,
    docx: &ImagenGris,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    dy: i32,
) -> (f32, f32) {
    let mut dif_gris = 0u64;
    let mut dif_tinta = 0u64;
    let mut total = 0u64;
    for y in (y0..y1).step_by(2) {
        let yy = y as i32 + dy;
        let valido = yy >= 0 && yy < docx.alto as i32;
        for x in (x0..x1).step_by(2) {
            let a = pdf.gris(x, y) as i32;
            let b = if valido {
                docx.gris(x, yy as u32) as i32
            } else {
                255
            };
            if !valido || (a - b).abs() > UMBRAL_DIFERENCIA_ZONA {
                dif_gris += 1;
            }
            if !valido
                || (a < UMBRAL_TINTA_OSCURA as i32) != (b < UMBRAL_TINTA_OSCURA as i32)
            {
                dif_tinta += 1;
            }
            total += 1;
        }
    }
    if total == 0 {
        return (0.0, 0.0);
    }
    (
        dif_gris as f32 / total as f32,
        dif_tinta as f32 / total as f32,
    )
}

/// Desplazamiento vertical global (dy en px) que minimiza la
/// diferencia de gris de TODA la página entre los dos renders.
/// Un único dy para toda la página: el desorden local no puede
/// arrastrarlo (en la boleta el mejor dy es 0 aunque la cabecera
/// descolocada querría +40), y por eso no calla desorden real como
/// hacía la búsqueda de dy por zona (v0.47). Devuelve 0 si ningún
/// desplazamiento mejora la página sin desplazar. El máximo se
/// redondea a par para que la búsqueda (paso 2) visite el 0 y todos
/// los dy pares: con el máximo impar (125 px a 100 ppp) la rejilla
/// caía solo en impares y un desplazamiento real de 30 px se medía
/// como 29.
pub fn desplazamiento_vertical_global(
    pdf: &ImagenGris,
    docx: &ImagenGris,
    dpi: f32,
) -> i32 {
    let max_dy = ((DESPLAZAMIENTO_GLOBAL_MAX_PT * dpi / 72.0).round() as i32 / 2) * 2;
    let (mut mejor_dy, mut mejor) = (
        0,
        diferencia_con_desplazamiento(pdf, docx, 0, 0, pdf.ancho, pdf.alto, 0).0,
    );
    let mut dy = -max_dy;
    while dy <= max_dy {
        let (v, _) = diferencia_con_desplazamiento(pdf, docx, 0, 0, pdf.ancho, pdf.alto, dy);
        if v < mejor {
            mejor = v;
            mejor_dy = dy;
        }
        dy += DESPLAZAMIENTO_GLOBAL_PASO_PX;
    }
    mejor_dy
}

/// Compara por zonas la página 1 (la única en la que el índice
/// alinea el mismo contenido cuando el Word repagina) y devuelve los
/// desajustes de zona junto al desplazamiento vertical global
/// encontrado (0 si no se buscó o si ninguno mejora la página):
/// el informe lo imprime como evidencia de qué explica el dy.
/// `filas` × `cols` es la rejilla (6×4 por defecto en el binario).
/// `tamano_docx_original` es el tamaño del render del Word ANTES de
/// reescalarlo al del PDF: si el tamaño de página difiere más de
/// UMBRAL_TAMANO_PAGINA_DISTINTO, la rejilla no puede emparejar dos
/// páginas distintas y se devuelve UNA sola entrada estructural en
/// vez de una por zona (v0.49: la p. 1 de un libro puede ser una
/// doble portada en ventana CropBox sobre carta mientras el Word
/// trae solo la contraportada en página cuadrada; 22 zonas
/// señaladas mentían sobre un solo hecho estructural).
pub fn analizar_zonas_pagina1(
    pdf: &ImagenGris,
    docx: &ImagenGris,
    filas: usize,
    cols: usize,
    dpi: f32,
    tamano_docx_original: (u32, u32),
) -> (Vec<DesajusteVisual>, i32) {
    let px_a_pt = 72.0 / dpi;
    if tamano_pagina_distinto(
        pdf.ancho,
        pdf.alto,
        tamano_docx_original.0,
        tamano_docx_original.1,
    ) {
        let detalle = format!(
            "la página 1 del Word mide {:.0}×{:.0} pt frente a {:.0}×{:.0} pt del PDF: la rejilla no puede emparejar dos páginas de distinto tamaño ni de distinto contenido (una doble portada frente a una portada suelta, o un formato distinto); se señala una sola vez en vez de por zonas",
            tamano_docx_original.0 as f32 * px_a_pt,
            tamano_docx_original.1 as f32 * px_a_pt,
            pdf.ancho as f32 * px_a_pt,
            pdf.alto as f32 * px_a_pt,
        );
        return (
            vec![DesajusteVisual {
                pagina: 1,
                tipo: TipoDesajuste::TamanoPaginaDistinto,
                region: "página 1 completa".to_string(),
                detalle,
            }],
            0,
        );
    }
    let zonas = comparar_zonas(pdf, docx, filas, cols);
    // Desplazamiento vertical global (v0.48): una zona señalada se
    // silencia solo si el dy global de la página la explica en gris
    // Y en tinta (misma doble condición que la zona superior, v0.46):
    // el gris solo puede alinearse por fondos planos con el texto
    // aún desordenado (la boleta f1: el gris baja y la tinta sube).
    // Solo se busca si hay alguna zona señalada.
    let dy = if zonas
        .iter()
        .any(|z| z.frac_difiere > UMBRAL_FRACCION_ZONA)
    {
        desplazamiento_vertical_global(pdf, docx, dpi)
    } else {
        0
    };
    let desajustes: Vec<DesajusteVisual> = zonas
        .into_iter()
        .filter(|z| z.frac_difiere > UMBRAL_FRACCION_ZONA)
        .filter(|z| {
            if dy == 0 {
                return true;
            }
            let y0 = (pdf.alto as usize * z.fila) / filas;
            let y1 = (pdf.alto as usize * (z.fila + 1)) / filas;
            let x0 = (pdf.ancho as usize * z.col) / cols;
            let x1 = (pdf.ancho as usize * (z.col + 1)) / cols;
            let (gris_dy, tinta_dy) = diferencia_con_desplazamiento(
                pdf,
                docx,
                x0 as u32,
                y0 as u32,
                x1 as u32,
                y1 as u32,
                dy,
            );
            !(gris_dy <= UMBRAL_FRACCION_ZONA && tinta_dy <= UMBRAL_FRACCION_ZONA)
        })
        .map(|z| {
            let y0 = pdf.alto as f32 * z.fila as f32 / filas as f32 * px_a_pt;
            let y1 = pdf.alto as f32 * (z.fila + 1) as f32 / filas as f32 * px_a_pt;
            let x0 = pdf.ancho as f32 * z.col as f32 / cols as f32 * px_a_pt;
            let x1 = pdf.ancho as f32 * (z.col + 1) as f32 / cols as f32 * px_a_pt;
            DesajusteVisual {
                pagina: 1,
                tipo: TipoDesajuste::ZonaDifiere,
                region: format!(
                    "zona fila {}, col {} (x {:.0}–{:.0} pt, y {:.0}–{:.0} pt)",
                    z.fila, z.col, x0, x1, y0, y1
                ),
                detalle: format!(
                    "{:.0}% de los píxeles difieren >{} niveles (dif. media {:.1}, tinta PDF {:.1}% → Word {:.1}%)",
                    z.frac_difiere * 100.0,
                    UMBRAL_DIFERENCIA_ZONA,
                    z.dif_media,
                    z.tinta_pdf * 100.0,
                    z.tinta_docx * 100.0
                ),
            }
        })
        .collect();
    (desajustes, dy)
}

/// Exceso de renglones de texto del Word frente al PDF (medido con
/// `pdftotext` sobre los dos renders) que avisa. Un nombre partido
/// en dos renglones suma una línea en el render aunque el .docx
/// traiga una sola celda: es la señal directa de los partidos.
/// Calibrado: registro 84.284 renglones en el PDF → 92.262 en el Word
/// (+9,5%). Un 5% deja fuera el ruido de paginación y de encabezados.
pub const UMBRAL_EXCESO_LINEAS: f32 = 0.05;

/// Compara los renglones de texto por página (vectores de
/// `pdftotext`, uno por página del PDF y uno por página del Word
/// renderizado). Si el Word trae muchos más renglones que el PDF,
/// algo se está partiendo en dos renglones al renderizar. Solo
/// señala el exceso (que falten renglones lo cubre la verificación
/// de contenido, no esta). Devuelve None si no hay exceso.
pub fn comparar_lineas(lineas_pdf: &[usize], lineas_docx: &[usize]) -> Option<DesajusteVisual> {
    let total_pdf: usize = lineas_pdf.iter().sum();
    let total_docx: usize = lineas_docx.iter().sum();
    if total_pdf == 0 || total_docx == 0 {
        return None;
    }
    let exceso = total_docx as f32 / total_pdf as f32 - 1.0;
    if exceso <= UMBRAL_EXCESO_LINEAS {
        return None;
    }
    Some(DesajusteVisual {
        pagina: 0,
        tipo: TipoDesajuste::RenglonesPartidos,
        region: "todo el documento".to_string(),
        detalle: format!(
            "{} renglones de texto en el PDF → {} en el Word renderizado ({:+.1}%): hay renglones partidos en dos",
            total_pdf,
            total_docx,
            exceso * 100.0
        ),
    })
}

/// Desajuste global de repaginación, o None si el conteo de páginas
/// está dentro de la tolerancia.
pub fn desajuste_repaginacion(paginas_pdf: u32, paginas_docx: u32) -> Option<DesajusteVisual> {
    if paginas_pdf == 0 || paginas_docx == 0 {
        return None;
    }
    let razon = paginas_docx as f32 / paginas_pdf as f32;
    if (0.90..=1.10).contains(&razon) {
        None
    } else {
        Some(DesajusteVisual {
            pagina: 0,
            tipo: TipoDesajuste::Repaginacion,
            region: "todo el documento".to_string(),
            detalle: format!(
                "el Word renderiza {} páginas frente a {} del PDF ({:+.0}%)",
                paginas_docx,
                paginas_pdf,
                (razon - 1.0) * 100.0
            ),
        })
    }
}

/// Overlay rojo/azul (idea del usuario, 2026-12-03): píxel solo en
/// el PDF en rojo, solo en el Word en azul, coincidente en gris.
/// «Solo» = tinta (< 128) en un lado y fondo (≥ 200) en el otro.
/// Devuelve los bytes de un PNG RGB.
pub fn overlay_rojo_azul(pdf: &ImagenGris, docx: &ImagenGris) -> Result<Vec<u8>, String> {
    if pdf.ancho != docx.ancho || pdf.alto != docx.alto {
        return Err("los renders deben tener el mismo tamaño para el overlay".to_string());
    }
    let mut rgb: Vec<u8> = Vec::with_capacity((pdf.ancho * pdf.alto * 3) as usize);
    for y in 0..pdf.alto {
        for x in 0..pdf.ancho {
            let a = pdf.gris(x, y);
            let b = docx.gris(x, y);
            let tinta_a = a < UMBRAL_TINTA_OSCURA;
            let tinta_b = b < UMBRAL_TINTA_OSCURA;
            let fondo_a = a >= 200;
            let fondo_b = b >= 200;
            if tinta_a && fondo_b {
                // Solo en el PDF: rojo.
                rgb.extend_from_slice(&[220, 40, 40]);
            } else if tinta_b && fondo_a {
                // Solo en el Word: azul.
                rgb.extend_from_slice(&[40, 80, 220]);
            } else {
                // Coincide (o ambos fondo, o ambos tinta): gris del PDF.
                rgb.extend_from_slice(&[a, a, a]);
            }
        }
    }
    let buf: image::RgbImage =
        image::ImageBuffer::from_raw(pdf.ancho, pdf.alto, rgb).ok_or("no se pudo armar el overlay")?;
    let mut bytes: Vec<u8> = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut bytes);
    image::DynamicImage::ImageRgb8(buf)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|e| format!("no se pudo codificar el overlay: {}", e))?;
    Ok(bytes)
}

#[cfg(test)]
mod pruebas_vera_ojos {
    use super::*;

    /// Página sintética: fondo blanco con un rectángulo gris (banda)
    /// arriba y renglones de tinta abajo. Todo en gris, sin
    /// depender de renders reales.
    fn pagina_sintetica(
        ancho: u32,
        alto: u32,
        banda: Option<(u32, u32, u32, u32, u8)>,
        renglones_y: &[(u32, u32)],
    ) -> ImagenGris {
        let mut datos = vec![255u8; (ancho * alto) as usize];
        if let Some((x0, y0, x1, y1, g)) = banda {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    datos[(y * ancho + x) as usize] = g;
                }
            }
        }
        for &(y0, y1) in renglones_y {
            for y in y0..=y1 {
                for x in 10..ancho - 10 {
                    datos[(y * ancho + x) as usize] = 0;
                }
            }
        }
        ImagenGris::desde_luma(ancho, alto, datos)
    }

    #[test]
    fn detectar_banda_encuentra_el_rectangulo_gris() {
        // Banda gris 142 en el 20% superior, como la del registro de prueba.
        let img = pagina_sintetica(800, 1200, Some((200, 80, 600, 130, 142)), &[]);
        let banda = detectar_banda(&img).expect("debe detectar la banda");
        assert_eq!(banda.gris, 142);
        assert!(banda.x0 <= 210 && banda.x1 >= 590);
        assert!(banda.y0 <= 85 && banda.y1 >= 125);
    }

    #[test]
    fn detectar_banda_sin_banda_devuelve_none() {
        let img = pagina_sintetica(800, 1200, None, &[(300, 312)]);
        assert!(detectar_banda(&img).is_none());
    }

    #[test]
    fn gris_mediano_ignora_la_tinta_dentro_de_la_banda() {
        // Banda 142 con un rectángulo negro dentro (el logo): la
        // mediana sigue siendo 142.
        let mut img = pagina_sintetica(800, 1200, Some((200, 80, 600, 130, 142)), &[]);
        for y in 90..110 {
            for x in 220..280 {
                img.datos[(y * 800 + x) as usize] = 0;
            }
        }
        assert_eq!(gris_mediano_en(&img, 200, 80, 600, 130), 142);
    }

    #[test]
    fn diferencia_banda_caza_la_banda_oscura_del_registro() {
        let pdf = pagina_sintetica(800, 1200, Some((200, 80, 600, 130, 142)), &[]);
        let docx = pagina_sintetica(800, 1200, Some((200, 80, 600, 130, 73)), &[]);
        let banda = detectar_banda(&pdf).unwrap();
        assert_eq!(diferencia_banda(&pdf, &docx, &banda), 69);
        assert!(diferencia_banda(&pdf, &docx, &banda) > UMBRAL_BANDA_GRIS);
        // La misma banda en los dos lados no avisa.
        assert_eq!(diferencia_banda(&pdf, &pdf, &banda), 0);
    }

    #[test]
    fn zona_superior_tinta_nueva_y_negro_nuevo() {
        // PDF: banda gris 142 arriba. Word: misma banda con dos
        // franjas de texto negro encima (el título solapado).
        let pdf = pagina_sintetica(800, 1200, Some((200, 80, 600, 130, 142)), &[]);
        let mut docx = pagina_sintetica(800, 1200, Some((200, 80, 600, 130, 142)), &[]);
        for y in 88..98 {
            for x in 250..550 {
                docx.datos[(y * 800 + x) as usize] = 0;
            }
        }
        for y in 104..114 {
            for x in 250..550 {
                docx.datos[(y * 800 + x) as usize] = 0;
            }
        }
        let tinta = fraccion_tinta_nueva(&pdf, &docx);
        assert!(tinta > UMBRAL_TINTA_NUEVA, "tinta={}", tinta);
        assert_eq!(fraccion_tinta_nueva(&pdf, &pdf), 0.0);
        // El fondo negro nuevo no entra en la tinta nueva (el PDF
        // ahí es blanco, no tono medio): es otra medida. Las dos
        // franjas del título son trazos finos: negro nuevo total
        // 2,5% pero sólido 0,5% (no avisa por negro).
        assert!(fraccion_negro_nuevo_solido(&pdf, &docx) < UMBRAL_NEGRO_NUEVO_SOLIDO);
        // Word con un rectángulo negro grande en la zona superior
        // donde el PDF es blanco: negro nuevo sólido, no tinta nueva.
        let mut docx2 = pdf.clone();
        for y in 150..280 {
            for x in 200..600 {
                docx2.datos[(y * 800 + x) as usize] = 0;
            }
        }
        assert!(fraccion_negro_nuevo_solido(&pdf, &docx2) > UMBRAL_NEGRO_NUEVO_SOLIDO);
        assert!(fraccion_tinta_nueva(&pdf, &docx2) < UMBRAL_TINTA_NUEVA);
        assert!(diferencia_zona_superior(&pdf, &docx2) > UMBRAL_ZONA_SUPERIOR);
        assert_eq!(diferencia_zona_superior(&pdf, &pdf), 0.0);
    }

    #[test]
    fn diferencia_tinta_zona_superior_mide_solo_la_tinta() {
        // Página 800×800 (zona superior 0–200): banda gris 142
        // arriba, rectángulo gris 191 (cabecera de tabla) y una
        // línea de texto negra, iguales en los dos lados.
        let pdf = pagina_sintetica(
            800,
            800,
            Some((200, 40, 600, 70, 142)),
            &[(90, 100)],
        );
        let mut pdf = pdf;
        for y in 120..150 {
            for x in 10..790 {
                pdf.datos[(y * 800 + x) as usize] = 191;
            }
        }
        // El mismo rectángulo gris 45 px más abajo: el gris difiere
        // (~29% de la zona) pero la tinta NO (191 no es tinta).
        let mut docx = pdf.clone();
        for y in 120..150 {
            for x in 10..790 {
                docx.datos[(y * 800 + x) as usize] = 255;
            }
        }
        for y in 160..190 {
            for x in 10..790 {
                docx.datos[(y * 800 + x) as usize] = 191;
            }
        }
        assert_eq!(diferencia_tinta_zona_superior(&pdf, &docx), 0.0);
        assert!(diferencia_zona_superior(&pdf, &docx) > UMBRAL_ZONA_SUPERIOR);
        // Y la página entera no señala zona que difiere: fondo
        // desplazado, contenido intacto (la cabecera de la tabla
        // 29 pt más abajo en el registro de prueba v0.45 daba ~20% de gris con
        // 4,4% de tinta).
        assert!(analizar_pagina(&pdf, &docx, 2, 100.0)
            .iter()
            .all(|d| d.tipo != TipoDesajuste::ZonaDifiere));
        // Un rectángulo negro nuevo sí es tinta que difiere.
        let mut docx2 = pdf.clone();
        for y in 150..230 {
            for x in 200..600 {
                docx2.datos[(y * 800 + x) as usize] = 0;
            }
        }
        let tinta = diferencia_tinta_zona_superior(&pdf, &docx2);
        assert!(
            tinta > UMBRAL_TINTA_ZONA_SUPERIOR,
            "tinta={}",
            tinta
        );
    }

    #[test]
    fn negro_nuevo_solido_umbral_uno_por_ciento() {
        // Página blanca 800×1200 (zona superior 0–300, 60.000
        // muestras): un rectángulo negro macizo pequeño (60×40 px,
        // sólido 0,69%) no avisa; uno grande (240×60 px, sólido
        // 5,0%) sí, y es el único aviso (gris 6,0% < 15% y tinta
        // 6,0% < 8%: la zona no avisa por desplazamiento). Y lo que
        // decide es la solidez, no el total: ocho barras finas
        // (700×4 px, 9,3% de negro nuevo total) no avisan porque la
        // erosión las borra (sólido 0,0%): es la negrita sustituta
        // de evolución (hasta 5,2% total, sólido ≤0,59%), frente al
        // fondo negro del registro de prueba v0.43 (sólido 9,6–12,9%) y la
        // figura de Cosmos p. 34 (sólido 3,2%).
        let pdf = pagina_sintetica(800, 1200, None, &[]);
        let mut poco = pdf.clone();
        for y in 100..140 {
            for x in 100..160 {
                poco.datos[(y * 800 + x) as usize] = 0;
            }
        }
        assert!(fraccion_negro_nuevo_solido(&pdf, &poco) < UMBRAL_NEGRO_NUEVO_SOLIDO);
        assert!(analizar_pagina(&pdf, &poco, 1, 100.0).is_empty());
        let mut trazos = pdf.clone();
        for k in 0..8 {
            for y in (100 + k * 20)..(104 + k * 20) {
                for x in 50..750 {
                    trazos.datos[(y * 800 + x) as usize] = 0;
                }
            }
        }
        assert!(fraccion_negro_nuevo(&pdf, &trazos) > 0.05);
        assert_eq!(fraccion_negro_nuevo_solido(&pdf, &trazos), 0.0);
        assert!(analizar_pagina(&pdf, &trazos, 1, 100.0).is_empty());
        let mut mucho = pdf.clone();
        for y in 100..160 {
            for x in 100..340 {
                mucho.datos[(y * 800 + x) as usize] = 0;
            }
        }
        assert!(fraccion_negro_nuevo_solido(&pdf, &mucho) > UMBRAL_NEGRO_NUEVO_SOLIDO);
        let d = analizar_pagina(&pdf, &mucho, 1, 100.0);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].tipo, TipoDesajuste::BandaMasOscura);
        assert!(d[0].detalle.contains("bloque macizo"));
        assert_eq!(fraccion_negro_nuevo_solido(&pdf, &pdf), 0.0);
    }

    #[test]
    fn analizar_pagina_identica_no_senala_nada_y_fondo_negro_si() {
        let pdf = pagina_sintetica(800, 1200, Some((200, 80, 600, 130, 142)), &[(400, 416)]);
        assert!(analizar_pagina(&pdf, &pdf, 1, 100.0).is_empty());
        // Fondo negro nuevo en la zona superior (debajo de la tira):
        // zona que difiere + banda más oscura, pero no título (el
        // negro cae sobre blanco, no sobre la tira) ni tira (la tira
        // sigue en su sitio y con su gris).
        let mut docx = pdf.clone();
        for y in 150..280 {
            for x in 200..600 {
                docx.datos[(y * 800 + x) as usize] = 0;
            }
        }
        let d = analizar_pagina(&pdf, &docx, 1, 100.0);
        assert_eq!(d.len(), 2);
        assert!(d.iter().any(|x| x.tipo == TipoDesajuste::ZonaDifiere));
        assert!(d.iter().any(|x| x.tipo == TipoDesajuste::BandaMasOscura));
        assert!(!d.iter().any(|x| x.tipo == TipoDesajuste::TituloSobreMembrete));
    }

    #[test]
    fn bandas_tinta_y_dobles_renglones() {
        // Geometría real del Word a 100 ppp: renglones de 17 px de
        // tinta con paso de inicio de 30 px; un renglón partido en
        // dos deja dos bandas cuyos inicios distan el interlineado
        // (25 px), y el renglón siguiente vuelve a caer a 30 px de
        // la segunda línea (la fila partida es más alta). Un solo
        // paso corto por renglón partido.
        let mut renglones: Vec<(u32, u32)> = Vec::new();
        let mut y = 400u32;
        for i in 0..10 {
            if i == 5 {
                renglones.push((y, y + 16));
                renglones.push((y + 25, y + 41));
                y += 55;
            } else {
                renglones.push((y, y + 16));
                y += 30;
            }
        }
        let img = pagina_sintetica(800, 1200, None, &renglones);
        let bandas = bandas_tinta(&img, 300, 1199);
        assert_eq!(bandas.len(), 11);
        assert_eq!(contar_dobles_renglones(&bandas), 1);
    }

    #[test]
    fn dobles_renglones_paso_regular_no_cuenta_nada() {
        let mut renglones: Vec<(u32, u32)> = Vec::new();
        let mut y = 400u32;
        for _ in 0..10 {
            renglones.push((y, y + 16));
            y += 30;
        }
        let img = pagina_sintetica(800, 1200, None, &renglones);
        let bandas = bandas_tinta(&img, 300, 1199);
        assert_eq!(contar_dobles_renglones(&bandas), 0);
    }

    #[test]
    fn desde_bytes_usa_luma_rec_601_no_rec_709() {
        // Un píxel rojo puro (255,0,0): Rec. 601 da 76 (tono
        // medio), Rec. 709 da 54 (< 60, «negro»). La calibración
        // de los umbrales (PIL) es 601; medir en 709 desplazaba
        // la tinta y el negro nuevo del membrete.
        use image::codecs::png::PngEncoder;
        use image::ImageEncoder;
        let mut rgb = image::RgbImage::new(1, 1);
        rgb.put_pixel(0, 0, image::Rgb([255, 0, 0]));
        let mut bytes: Vec<u8> = Vec::new();
        PngEncoder::new(&mut bytes)
            .write_image(rgb.as_raw(), 1, 1, image::ColorType::Rgb8)
            .expect("PNG sintético");
        let gris = ImagenGris::desde_bytes(&bytes).expect("decodifica");
        assert_eq!(gris.gris(0, 0), 76);
    }

    #[test]
    fn dobles_renglones_modal_28_y_paso_25_cuenta_y_pdf_no() {
        // Geometría real del registro de prueba v045 a 100 ppp (renders
        // guardados): el PDF tiene paso modal 27 y pasos 27–28
        // (0 partidos); el Word tiene modal 28 y pasos de 25 px
        // (el interlineado dentro del nombre partido, 25/28 =
        // 0,89). Con el umbral viejo (0,88) esos 25 px escapaban
        // y el detector daba 0 en el Word pese a los partidos.
        let pasos_pdf = [27u32, 28, 27, 28, 27, 28, 27, 28, 27, 28, 27];
        let mut bandas_pdf: Vec<(u32, u32)> = Vec::new();
        let mut y = 400u32;
        for p in pasos_pdf {
            bandas_pdf.push((y, y + 16));
            y += p;
        }
        bandas_pdf.push((y, y + 16));
        assert_eq!(contar_dobles_renglones(&bandas_pdf), 0);
        let pasos_word = [28u32, 25, 28, 28, 25, 28, 27, 28, 25, 28, 28];
        let mut bandas_word: Vec<(u32, u32)> = Vec::new();
        let mut y = 400u32;
        for p in pasos_word {
            bandas_word.push((y, y + 16));
            y += p;
        }
        bandas_word.push((y, y + 16));
        assert_eq!(contar_dobles_renglones(&bandas_word), 3);
    }

    #[test]
    fn comparar_renglones_muestreados_agrega_y_exige_exceso() {
        // PDF: 0 dobles en 4 páginas; Word: 8 + 9 + 11 + 2 = 30.
        let pdf = vec![MedidaRenglones { bandas: 32, dobles: 0 }; 4];
        let docx = vec![
            MedidaRenglones { bandas: 40, dobles: 8 },
            MedidaRenglones { bandas: 40, dobles: 9 },
            MedidaRenglones { bandas: 41, dobles: 11 },
            MedidaRenglones { bandas: 11, dobles: 2 },
        ];
        let d = comparar_renglones_muestreados(&pdf, &docx, 0.095)
            .expect("30 frente a 0 con pdftotext +9,5% avisa");
        assert_eq!(d.tipo, TipoDesajuste::RenglonesPartidos);
        assert!(d.detalle.contains("30"));
        assert!(d.detalle.contains("+9.5%"));
        // Sin exceso de pasos (2 frente a 0) no avisa aunque
        // pdftotext confirme.
        let docx_poco = vec![MedidaRenglones { bandas: 40, dobles: 2 }];
        assert!(comparar_renglones_muestreados(&pdf, &docx_poco, 0.095).is_none());
        // Con exceso de pasos pero sin confirmación de pdftotext
        // (+0,0%: prosa con interlineado variable, o filas
        // comprimidas) no avisa: es la puerta v0.47.
        assert!(comparar_renglones_muestreados(&pdf, &docx, 0.0).is_none());
        assert!(comparar_renglones_muestreados(&pdf, &docx, -0.07).is_none());
        // En el umbral de pdftotext (5,0% justo) tampoco: hace
        // falta superar el 5%.
        assert!(comparar_renglones_muestreados(&pdf, &docx, 0.05).is_none());
    }

    #[test]
    fn comparar_zonas_identicas_da_cero_y_el_cambio_se_localiza() {
        let a = pagina_sintetica(800, 1200, Some((200, 80, 600, 130, 142)), &[(400, 413)]);
        let zonas = comparar_zonas(&a, &a, 6, 4);
        assert_eq!(zonas.len(), 24);
        assert!(zonas.iter().all(|z| z.frac_difiere == 0.0));
        // Un rectángulo negro nuevo en la zona fila 1, col 2
        // (22,5% de la zona: por encima del umbral del 15%).
        let mut b = a.clone();
        for y in 250..300 {
            for x in 420..600 {
                b.datos[(y * 800 + x) as usize] = 0;
            }
        }
        let zonas = comparar_zonas(&a, &b, 6, 4);
        let marcada: Vec<&ZonaDif> = zonas
            .iter()
            .filter(|z| z.frac_difiere > UMBRAL_FRACCION_ZONA)
            .collect();
        assert_eq!(marcada.len(), 1);
        assert_eq!((marcada[0].fila, marcada[0].col), (1, 2));
    }

    #[test]
    fn desplazamiento_global_vertical_explica_la_traslacion_y_no_el_desorden() {
        // Página sintética 200×300: banda gris y dos renglones negros.
        let pdf = pagina_sintetica(
            200,
            300,
            Some((20, 40, 180, 60, 142)),
            &[(100, 112), (200, 212)],
        );
        // Misma página 30 px más abajo: desplazamiento sistemático.
        let docx = pagina_sintetica(
            200,
            300,
            Some((20, 70, 180, 90, 142)),
            &[(130, 142), (230, 242)],
        );
        assert_eq!(desplazamiento_vertical_global(&pdf, &docx, 100.0), 30);
        // Sin el dy las zonas se señalarían (la banda y los renglones
        // caen en otro sitio); con el dy global se silencian todas.
        let (zonas, dy) = analizar_zonas_pagina1(&pdf, &docx, 6, 4, 100.0, (200, 300));
        assert_eq!(dy, 30);
        assert!(zonas.is_empty());
        // Sin desplazar no hay nada que explicar.
        assert_eq!(desplazamiento_vertical_global(&pdf, &pdf, 100.0), 0);
        // Desorden local con el mismo desplazamiento global: la banda
        // estrecha (x20–100 en vez de x20–180) deja la zona f1c2 sin
        // explicar aunque el dy global siga siendo +30.
        let docx_desorden = pagina_sintetica(
            200,
            300,
            Some((20, 70, 100, 90, 142)),
            &[(130, 142), (230, 242)],
        );
        assert_eq!(
            desplazamiento_vertical_global(&pdf, &docx_desorden, 100.0),
            30
        );
        let (zonas, dy) = analizar_zonas_pagina1(&pdf, &docx_desorden, 6, 4, 100.0, (200, 300));
        assert_eq!(dy, 30);
        assert!(zonas.iter().any(|d| d.region.contains("fila 1, col 2")));
        // Y un renglón movido a otra fila tampoco se explica: el
        // segundo renglón cae 30 px más abajo de donde el dy lo espera.
        let docx_renglon = pagina_sintetica(
            200,
            300,
            Some((20, 70, 180, 90, 142)),
            &[(130, 142), (260, 272)],
        );
        let (zonas, _) = analizar_zonas_pagina1(&pdf, &docx_renglon, 6, 4, 100.0, (200, 300));
        assert!(zonas.iter().any(|d| d.region.contains("fila 4")));
    }

    #[test]
    fn tamano_pagina_distinto_umbral_diez_por_ciento() {
        // Igual o casi igual (una diferencia de papel) no es
        // «distinto tamaño».
        assert!(!tamano_pagina_distinto(850, 1100, 850, 1100));
        assert!(!tamano_pagina_distinto(850, 1100, 850, 1155)); // +5% alto
        assert!(!tamano_pagina_distinto(850, 1100, 808, 1100)); // -5% ancho
        assert!(!tamano_pagina_distinto(850, 1100, 850, 1210)); // +10% justo
        // Por encima del 10% en una sola dimensión sí lo es.
        assert!(tamano_pagina_distinto(850, 1100, 850, 1211));
        assert!(!tamano_pagina_distinto(850, 1100, 765, 1100)); // -10% justo no
        assert!(tamano_pagina_distinto(850, 1100, 764, 1100));
        // Cosmos p. 1: carta 850×1100 frente a cuadrada 409×401.
        assert!(tamano_pagina_distinto(850, 1100, 409, 401));
    }

    #[test]
    fn rejilla_pagina_distinto_tamano_da_una_entrada_estructural() {
        // Las dos imágenes que recibe la función ya vienen
        // reescaladas al mismo tamaño (como las pasa el binario);
        // lo que difiere es el tamaño ORIGINAL del render del Word.
        let pdf = pagina_sintetica(
            200,
            300,
            Some((20, 40, 180, 60, 142)),
            &[(100, 112), (200, 212)],
        );
        let docx = pdf.clone();
        // Tamaño original del Word: la mitad (otra página).
        let (zonas, dy) = analizar_zonas_pagina1(&pdf, &docx, 6, 4, 100.0, (100, 150));
        assert_eq!(dy, 0);
        assert_eq!(zonas.len(), 1);
        assert_eq!(zonas[0].tipo, TipoDesajuste::TamanoPaginaDistinto);
        assert_eq!(zonas[0].pagina, 1);
        assert!(zonas[0].detalle.contains("144"));
        assert!(zonas[0].detalle.contains("72"));
        // Y aunque las imágenes difieran en todas las zonas, sigue
        // siendo una sola entrada: la rejilla no decide.
        let mut docx_distinto = pdf.clone();
        for v in docx_distinto.datos.iter_mut() {
            *v = 0;
        }
        let (zonas, _) = analizar_zonas_pagina1(&pdf, &docx_distinto, 6, 4, 100.0, (100, 150));
        assert_eq!(zonas.len(), 1);
        assert_eq!(zonas[0].tipo, TipoDesajuste::TamanoPaginaDistinto);
    }

    #[test]
    fn rejilla_tamano_casi_igual_sigue_comparando() {
        let pdf = pagina_sintetica(
            200,
            300,
            Some((20, 40, 180, 60, 142)),
            &[(100, 112), (200, 212)],
        );
        // Un 5% más alto (carta frente a A4): la rejilla sigue.
        let (zonas, dy) = analizar_zonas_pagina1(&pdf, &pdf, 6, 4, 100.0, (200, 315));
        assert_eq!(dy, 0);
        assert!(zonas.is_empty());
    }

    #[test]
    fn overlay_rojo_azul_colorea_solo_lo_que_difiere() {
        let pdf = pagina_sintetica(100, 100, None, &[(10, 20)]);
        let mut docx = pagina_sintetica(100, 100, None, &[(10, 20)]);
        for y in 50..60 {
            for x in 10..90 {
                docx.datos[(y * 100 + x) as usize] = 0;
            }
        }
        let png = overlay_rojo_azul(&pdf, &docx).expect("overlay");
        let img = ImagenGris::desde_bytes(&png).expect("el overlay es un PNG válido");
        assert_eq!((img.ancho, img.alto), (100, 100));
        // El overlay es RGB: se lee como gris, pero al menos no
        // falla y conserva el tamaño. El color se verifica en el
        // binario con el PNG real.
    }

    #[test]
    fn repaginacion_dentro_de_tolerancia_no_avisa_y_fuera_si() {
        assert!(desajuste_repaginacion(740, 740).is_none());
        assert!(desajuste_repaginacion(740, 800).is_none());
        let d = desajuste_repaginacion(740, 1014).expect("1014/740 avisa");
        assert_eq!(d.tipo, TipoDesajuste::Repaginacion);
        assert!(d.detalle.contains("1014"));
    }

    #[test]
    fn comparar_lineas_caza_el_exceso_de_renglones_y_no_el_ruido() {
        // Registro de prueba: ~40 renglones/pág en el PDF, ~50 en el Word.
        let pdf = vec![40usize; 740];
        let docx = vec![50usize; 740];
        let d = comparar_lineas(&pdf, &docx).expect("el exceso del 25% avisa");
        assert_eq!(d.tipo, TipoDesajuste::RenglonesPartidos);
        assert!(d.detalle.contains("+25"));
        // Un 3% de más (ruido de encabezados) no avisa.
        let docx_ruido = vec![41usize; 740];
        assert!(comparar_lineas(&pdf, &docx_ruido).is_none());
        // Menos renglones no es un partido: no avisa aquí (lo cubre
        // la verificación de contenido).
        let docx_menos = vec![30usize; 740];
        assert!(comparar_lineas(&pdf, &docx_menos).is_none());
    }
}
