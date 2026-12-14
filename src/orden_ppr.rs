//! Orden de los hijos de `w:pPr` según el esquema OOXML (v0.42, punto 10).
//!
//! El esquema (`CT_PPr`, ECMA-376, `wml.xsd`) fija una secuencia para los
//! hijos de `w:pPr`: cada hijo aparece como mucho una vez y en su posición.
//! Word es tolerante y lee un `pPr` desordenado, pero el archivo no es
//! válido según el esquema. En v0.41, 446 párrafos del Cosmos salían con
//! los hijos fuera de orden (424 `ind` antes de `spacing`, 19 `jc` antes
//! de `ind`, 3 `ind` antes de `framePr`).
//!
//! Regla general del escritor (no un parche para un documento): ningún
//! emisor de `pPr` concatena los hijos a mano en el orden en que los
//! calcula. Todos los emisores con más de un hijo posible usan el
//! constructor [`PPr`], que ordena los hijos por su posición en el
//! esquema al serializar, y toda parte XML pasa por
//! [`validar_orden_ppr`] dentro de `validar_xml` antes de escribirse en
//! el .docx: un `pPr` fuera de orden ya no puede salir del motor, falle
//! la conversión con un error claro en vez de escribir un archivo
//! inválido.

/// Secuencia completa de los hijos de `w:pPr` según `CT_PPr` (ECMA-376).
///
/// El índice en esta tabla ES la posición del hijo en el esquema. Los
/// cuatro que se veían desordenados en v0.41 quedan así:
/// `framePr` (4) < `spacing` (21) < `ind` (22) < `jc` (26).
pub const ORDEN_PPR: &[&str] = &[
    "w:pStyle",            // 0
    "w:keepNext",          // 1
    "w:keepLines",         // 2
    "w:pageBreakBefore",   // 3
    "w:framePr",           // 4
    "w:widowControl",      // 5
    "w:numPr",             // 6
    "w:suppressLineNumbers", // 7
    "w:pBdr",              // 8
    "w:shd",               // 9
    "w:tabs",              // 10
    "w:suppressAutoHyphens", // 11
    "w:kinsoku",           // 12
    "w:wordWrap",          // 13
    "w:overflowPunct",     // 14
    "w:topLinePunct",      // 15
    "w:autoSpaceDE",       // 16
    "w:autoSpaceDN",       // 17
    "w:bidi",              // 18
    "w:adjustRightInd",    // 19
    "w:snapToGrid",        // 20
    "w:spacing",           // 21
    "w:ind",               // 22
    "w:contextualSpacing", // 23
    "w:mirrorIndents",     // 24
    "w:suppressOverlap",   // 25
    "w:jc",                // 26
    "w:textDirection",     // 27
    "w:textAlignment",     // 28
    "w:textboxTightWrap",  // 29
    "w:outlineLvl",        // 30
    "w:divId",             // 31
    "w:cnfStyle",          // 32
    "w:rPr",               // 33
    "w:sectPr",            // 34
    "w:pPrChange",         // 35
];

/// Secuencia completa de los hijos de `w:rPr` según `CT_RPr` (ECMA-376).
///
/// Solo los que el escritor emite importan en la práctica, pero la
/// tabla es la del esquema para que el validador señale también un
/// hijo fuera de sitio que hoy no emitimos. Los que se veían
/// desordenados en v0.42 quedan así: `rFonts` (1) < `color` (20) <
/// `sz` (25) < `highlight` (27) < `u` (28) < `vertAlign` (32) <
/// `lang` (35).
pub const ORDEN_RPR: &[&str] = &[
    "w:rStyle",     // 0
    "w:rFonts",     // 1
    "w:b",          // 2
    "w:bCs",        // 3
    "w:i",          // 4
    "w:iCs",        // 5
    "w:caps",       // 6
    "w:smallCaps",  // 7
    "w:strike",     // 8
    "w:dstrike",    // 9
    "w:outline",    // 10
    "w:shadow",     // 11
    "w:emboss",     // 12
    "w:imprint",    // 13
    "w:noProof",    // 14
    "w:snapToGrid", // 15
    "w:vanish",     // 16
    "w:webHidden",  // 17
    "w:color",      // 18
    "w:spacing",    // 19
    "w:w",          // 20
    "w:kern",       // 21
    "w:position",   // 22
    "w:sz",         // 23
    "w:szCs",       // 24
    "w:highlight",  // 25
    "w:u",          // 26
    "w:effect",     // 27
    "w:bdr",        // 28
    "w:shd",        // 29
    "w:fitText",    // 30
    "w:vertAlign",  // 31
    "w:rtl",        // 32
    "w:cs",         // 33
    "w:em",         // 34
    "w:lang",       // 35
    "w:eastAsianLayout", // 36
    "w:specVanish", // 37
    "w:oMath",      // 38
];

/// Secuencia completa de los hijos de `w:tblPr` según `CT_TblPr`.
/// Lo que se veía desordenado en v0.42: `tblInd` (9) < `tblBorders`
/// (10) < `tblLayout` (12) < `tblCellMar` (13); el tblCellMar iba
/// antes que los bordes.
pub const ORDEN_TBLPR: &[&str] = &[
    "w:tblStyle",           // 0
    "w:tblpPr",             // 1
    "w:tblOverlap",         // 2
    "w:bidiVisual",         // 3
    "w:tblStyleRowBandSize", // 4
    "w:tblStyleColBandSize", // 5
    "w:tblW",               // 6
    "w:jc",                 // 7
    "w:tblCellSpacing",     // 8
    "w:tblInd",             // 9
    "w:tblBorders",         // 10
    "w:shd",                // 11
    "w:tblLayout",          // 12
    "w:tblCellMar",         // 13
    "w:tblLook",            // 14
    "w:tblCaption",         // 15
    "w:tblDescription",     // 16
    "w:tblPrChange",        // 17
];

/// Secuencia completa de los hijos de `w:trPr` según `CT_TrPr`.
/// Lo que se veía desordenado en v0.42: `cantSplit` (6) < `tblHeader`
/// (8); el encabezado emitía tblHeader antes que cantSplit.
pub const ORDEN_TRPR: &[&str] = &[
    "w:cnfStyle",     // 0
    "w:divId",        // 1
    "w:gridBefore",   // 2
    "w:gridAfter",    // 3
    "w:wBefore",      // 4
    "w:wAfter",       // 5
    "w:cantSplit",    // 6
    "w:trHeight",     // 7
    "w:tblHeader",    // 8
    "w:tblCellSpacing", // 9
    "w:jc",           // 10
    "w:hidden",       // 11
];

/// Secuencia completa de los hijos de `w:tcPr` según `CT_TcPr`.
/// Lo que se veía desordenado en v0.42: `tcBorders` (5) < `shd` (6)
/// < `tcMar` (8); el sombreado iba antes que los bordes en las
/// celdas sombreadas sin bordes.
pub const ORDEN_TCPR: &[&str] = &[
    "w:cnfStyle",     // 0
    "w:tcW",          // 1
    "w:gridSpan",     // 2
    "w:hMerge",       // 3
    "w:vMerge",       // 4
    "w:tcBorders",    // 5
    "w:shd",          // 6
    "w:noWrap",       // 7
    "w:tcMar",        // 8
    "w:textDirection", // 9
    "w:tcFitText",    // 10
    "w:vAlign",       // 11
    "w:hideMark",     // 12
    "w:headers",      // 13
];

/// Secuencia completa de los hijos de `w:sectPr` según `CT_SectPr`.
/// Lo que se veía desordenado en v0.42: el sectPr final del cuerpo
/// emitía `cols` (11) antes de `pgMar` (6) y de `pgNumType` (10).
/// `headerReference` y `footerReference` se repiten (una por tipo:
/// default, first, even): el validador las admite repetidas.
pub const ORDEN_SECTPR: &[&str] = &[
    "w:headerReference", // 0
    "w:footerReference", // 1
    "w:footnotePr",      // 2
    "w:endnotePr",       // 3
    "w:type",            // 4
    "w:pgSz",            // 5
    "w:pgMar",           // 6
    "w:paperSrc",        // 7
    "w:pgBorders",       // 8
    "w:lnNumType",       // 9
    "w:pgNumType",       // 10
    "w:cols",            // 11
    "w:formProt",        // 12
    "w:vAlign",          // 13
    "w:noEndnote",       // 14
    "w:titlePg",         // 15
    "w:textDirection",   // 16
    "w:bidi",            // 17
    "w:rtlGutter",       // 18
    "w:docGrid",         // 19
    "w:printerSettings", // 20
];


/// Secuencia de los hijos de `wps:wsp` según `CT_WordprocessingShape`
/// (v0.76, R73): qué pasa — hasta v0.75 el escritor emitía
/// `bodyPr` antes de `txbx` en toda forma con texto (253 en el
/// árbol, 171 en el pesado); por qué importa — el esquema exige
/// `txbx` antes de `bodyPr` y un lector estricto (Word real)
/// puede ignorar el texto de la forma y dejar la cápsula vacía,
/// mientras los renderizadores tolerantes lo muestran. El
/// validador lo vigila en cada parte XML antes de escribir.
pub const ORDEN_WSP: &[&str] = &[
    "wps:cNvPr",   // 0
    "wps:cNvSpPr", // 1
    "wps:spPr",    // 2
    "wps:style",   // 3
    "wps:txbx",    // 4
    "wps:bodyPr",  // 5
];

/// (v0.77, R87) Orden de hijos en las demás partes principales
/// que el escritor emite: tablas, numeración, estilos y dibujos.
/// Qué pasa — el validador R73 solo cubría propiedades (pPr, rPr,
/// tblPr… y wsp); un hijo fuera de orden en `w:tbl`, `w:numbering`
/// o `wp:anchor` salía sin que nadie lo viera, y Word real es el
/// lector estricto que ya castigó el orden en v0.75. Por qué
/// importa — la puerta automática debe cubrir todo lo que el
/// escritor emite, no solo lo que ya falló una vez. Los hijos
/// repetibles del esquema van en la lista de repetidos de cada
/// regla.
pub const ORDEN_TBL: &[&str] = &["w:tblPr", "w:tblGrid", "w:tr"];
pub const ORDEN_TR: &[&str] = &["w:trPr", "w:tc"];
pub const ORDEN_TC: &[&str] = &["w:tcPr", "w:p", "w:tbl"];
pub const ORDEN_NUMBERING: &[&str] = &[
    "w:numPicBullet",
    "w:abstractNum",
    "w:num",
    "w:numIdMacCleanup",
];
pub const ORDEN_ABSTRACTNUM: &[&str] = &[
    "w:nsid",
    "w:multiLevelType",
    "w:tmpl",
    "w:name",
    "w:styleLink",
    "w:numStyleLink",
    "w:lvl",
];
pub const ORDEN_LVL: &[&str] = &[
    "w:start",
    "w:numFmt",
    "w:lvlRestart",
    "w:pStyle",
    "w:isLgl",
    "w:suff",
    "w:lvlText",
    "w:lvlPicBulletId",
    "w:legacy",
    "w:lvlJc",
    "w:pPr",
    "w:rPr",
];
pub const ORDEN_NUM: &[&str] = &["w:abstractNumId", "w:lvlOverride"];
pub const ORDEN_LVLOVERRIDE: &[&str] = &["w:startOverride", "w:lvl"];
pub const ORDEN_STYLES: &[&str] = &["w:docDefaults", "w:latentStyles", "w:style"];
pub const ORDEN_STYLE: &[&str] = &[
    "w:name",
    "w:aliases",
    "w:basedOn",
    "w:next",
    "w:link",
    "w:autoRedefine",
    "w:hidden",
    "w:uiPriority",
    "w:semiHidden",
    "w:unhideWhenUsed",
    "w:qFormat",
    "w:locked",
    "w:personal",
    "w:personalCompose",
    "w:personalReply",
    "w:rsid",
    "w:pPr",
    "w:rPr",
    "w:tblPr",
    "w:trPr",
    "w:tcPr",
    "w:tblStylePr",
];
pub const ORDEN_ANCHOR: &[&str] = &[
    "wp:simplePos",
    "wp:positionH",
    "wp:positionV",
    "wp:extent",
    "wp:effectExtent",
    "wp:wrapNone",
    "wp:wrapSquare",
    "wp:wrapTight",
    "wp:wrapThrough",
    "wp:wrapTopAndBottom",
    "wp:docPr",
    "wp:cNvGraphicFramePr",
    "a:graphic",
];
pub const ORDEN_INLINE: &[&str] = &[
    "wp:extent",
    "wp:effectExtent",
    "wp:docPr",
    "wp:cNvGraphicFramePr",
    "a:graphic",
];
pub const ORDEN_SPPR: &[&str] = &[
    "a:xfrm",
    "a:custGeom",
    "a:prstGeom",
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:blipFill",
    "a:pattFill",
    "a:grpFill",
    "a:ln",
    "a:effectLst",
    "a:effectDag",
    "a:scene3d",
    "a:sp3d",
    "a:extLst",
];
pub const ORDEN_LN: &[&str] = &[
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:pattFill",
    "a:prstDash",
    "a:custDash",
    "a:round",
    "a:bevel",
    "a:miter",
    "a:headEnd",
    "a:tailEnd",
];

/// Posición de un hijo en el esquema (`None` si no es hijo de `w:pPr`).
pub fn rango_ppr(nombre: &str) -> Option<usize> {
    ORDEN_PPR.iter().position(|n| *n == nombre)
}

/// Constructor de `w:pPr` que emite los hijos siempre en el orden del
/// esquema, se añadan en el orden en que se añadan.
///
/// Cada hijo se guarda con su posición del esquema y `a_xml` los
/// serializa ordenados (orden estable: dos hijos iguales conservan el
/// orden en que se añadieron, pero el esquema no admite duplicados, así
/// que el validador los señala). Un hijo con XML vacío no se añade.
#[derive(Default)]
pub struct PPr {
    hijos: Vec<(usize, String)>,
}

impl PPr {
    pub fn new() -> Self {
        Self::default()
    }

    /// Añade el hijo `nombre` con su XML ya serializado. `nombre` debe
    /// ser el nombre cualificado (`w:spacing`, `w:ind`, ...); un nombre
    /// fuera de la tabla se emite al final y el validador lo señala.
    pub fn con(mut self, nombre: &str, xml: impl Into<String>) -> Self {
        let xml = xml.into();
        if !xml.is_empty() {
            let rango = rango_ppr(nombre).unwrap_or(usize::MAX);
            self.hijos.push((rango, xml));
        }
        self
    }

    /// Como [`PPr::con`], pero solo añade el hijo si `condicion` es
    /// cierta.
    pub fn con_si(self, condicion: bool, nombre: &str, xml: impl Into<String>) -> Self {
        if condicion {
            self.con(nombre, xml)
        } else {
            self
        }
    }

    /// Serializa el `w:pPr` completo, hijos en orden del esquema.
    pub fn a_xml(mut self) -> String {
        // Orden estable por posición del esquema: el emisor puede
        // añadir los hijos en cualquier orden.
        self.hijos.sort_by_key(|(rango, _)| *rango);
        let mut s = String::from("<w:pPr>");
        for (_, xml) in self.hijos {
            s.push_str(&xml);
        }
        s.push_str("</w:pPr>");
        s
    }
}

/// Valida el orden de los hijos de cada `w:pPr` de un XML y devuelve
/// una línea por violación, vacía si todo está en orden.
///
/// Comprueba tres cosas por cada `w:pPr`:
/// - que los hijos salgan en orden creciente según `CT_PPr`;
/// - que ningún hijo se repita (el esquema admite cada uno como mucho
///   una vez; en v0.41 un párrafo con sangría izquierda y derecha
///   emitía DOS `w:ind`);
/// - que no haya hijos desconocidos (fuera de la secuencia del esquema).
///
/// Solo mira los hijos DIRECTOS del `pPr`: los hijos de `w:rPr` o de
/// `w:sectPr` anidados no se confunden con hijos del `pPr`. Cubre
/// `document.xml`, `styles.xml`, `numbering.xml` y cualquier otra parte
/// que traiga `w:pPr` (estilos, niveles de lista, pies, encabezados).
pub fn validar_orden_ppr(xml: &str) -> Vec<String> {
    validar_orden_multiples(xml, &[("w:pPr", ORDEN_PPR, &[])])
}

/// Valida el orden de los hijos de cada `w:rPr` (CT_RPr).
pub fn validar_orden_rpr(xml: &str) -> Vec<String> {
    validar_orden_multiples(xml, &[("w:rPr", ORDEN_RPR, &[])])
}

/// Valida el orden de los hijos de cada `w:tblPr` (CT_TblPr).
pub fn validar_orden_tblpr(xml: &str) -> Vec<String> {
    validar_orden_multiples(xml, &[("w:tblPr", ORDEN_TBLPR, &[])])
}

/// Valida el orden de los hijos de cada `w:trPr` (CT_TrPr).
pub fn validar_orden_trpr(xml: &str) -> Vec<String> {
    validar_orden_multiples(xml, &[("w:trPr", ORDEN_TRPR, &[])])
}

/// Valida el orden de los hijos de cada `w:tcPr` (CT_TcPr).
pub fn validar_orden_tcpr(xml: &str) -> Vec<String> {
    validar_orden_multiples(xml, &[("w:tcPr", ORDEN_TCPR, &[])])
}

/// Valida el orden de los hijos de cada `w:sectPr` (CT_SectPr).
/// `headerReference` y `footerReference` se admiten repetidas (una
/// por tipo: default, first, even).
pub fn validar_orden_sectpr(xml: &str) -> Vec<String> {
    validar_orden_multiples(
        xml,
        &[(
            "w:sectPr",
            ORDEN_SECTPR,
            &["w:headerReference", "w:footerReference"],
        )],
    )
}

/// Valida el orden de los hijos de cada `wps:wsp`
/// (CT_WordprocessingShape, v0.76 R73).
pub fn validar_orden_wsp(xml: &str) -> Vec<String> {
    validar_orden_multiples(xml, &[("wps:wsp", ORDEN_WSP, &[])])
}

/// Valida en UNA sola pasada los siete padres que el escritor emite
/// con hijos ordenados por el esquema (v0.43, punto 10): `w:pPr`,
/// `w:rPr`, `w:tblPr`, `w:trPr`, `w:tcPr`, `w:sectPr` y, desde
/// v0.76 (R73), `wps:wsp`. La puerta por
/// versión (`validar_xml`) usa esta función: un hijo fuera de orden
/// en cualquiera de ellos ya no puede salir del motor.
pub fn validar_orden_documento(xml: &str) -> Vec<String> {
    validar_orden_multiples(
        xml,
        &[
            ("w:pPr", ORDEN_PPR, &[]),
            ("w:rPr", ORDEN_RPR, &[]),
            ("w:tblPr", ORDEN_TBLPR, &[]),
            ("w:trPr", ORDEN_TRPR, &[]),
            ("w:tcPr", ORDEN_TCPR, &[]),
            (
                "w:sectPr",
                ORDEN_SECTPR,
                &["w:headerReference", "w:footerReference"],
            ),
            ("wps:wsp", ORDEN_WSP, &[]),
            // (v0.77, R87) Partes principales.
            ("w:tbl", ORDEN_TBL, &["w:tr"]),
            ("w:tr", ORDEN_TR, &["w:tc"]),
            ("w:tc", ORDEN_TC, &["w:p", "w:tbl"]),
            (
                "w:numbering",
                ORDEN_NUMBERING,
                &["w:numPicBullet", "w:abstractNum", "w:num"],
            ),
            ("w:abstractNum", ORDEN_ABSTRACTNUM, &["w:lvl"]),
            ("w:lvl", ORDEN_LVL, &[]),
            ("w:num", ORDEN_NUM, &["w:lvlOverride"]),
            ("w:lvlOverride", ORDEN_LVLOVERRIDE, &[]),
            ("w:styles", ORDEN_STYLES, &["w:style"]),
            ("w:style", ORDEN_STYLE, &["w:tblStylePr"]),
            ("wp:anchor", ORDEN_ANCHOR, &[]),
            ("wp:inline", ORDEN_INLINE, &[]),
            ("a:spPr", ORDEN_SPPR, &[]),
            ("a:ln", ORDEN_LN, &[]),
        ],
    )
}

/// Núcleo genérico: valida que los hijos directos de cada elemento
/// de `reglas` sigan el orden de su tabla (nombres cualificados).
/// Cada regla es (nombre del padre, orden de sus hijos, hijos que el
/// esquema admite repetidos). Devuelve una línea por violación; vacía
/// si todo está en orden. Una sola pasada del XML para todas las
/// reglas: los padres se anidan (un `pPr` contiene `rPr` y `sectPr`)
/// y cada marco sabe a qué regla pertenece.
fn validar_orden_multiples(
    xml: &str,
    reglas: &[(&str, &[&str], &[&str])],
) -> Vec<String> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut violaciones: Vec<String> = Vec::new();
    let mut lector = Reader::from_str(xml);
    lector.config_mut().check_end_names = false;
    // Pila de nombres locales abiertos, para saber quién es el padre
    // directo de cada elemento que se lee.
    let mut pila: Vec<Vec<u8>> = Vec::new();
    // Marcos de cada padre abierto: (índice 1-based dentro de su
    // regla, índice de la regla, hijos directos).
    let mut marcos: Vec<(usize, usize, Vec<String>)> = Vec::new();
    let mut contadores = vec![0usize; reglas.len()];
    let mut buf = Vec::new();
    loop {
        match lector.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let nombre = e.name().as_ref().to_vec();
                if let Some(padre) = pila.last() {
                    if let Some(ri) = reglas
                        .iter()
                        .position(|(n, _, _)| n.as_bytes() == padre.as_slice())
                    {
                        if let Some(marco) =
                            marcos.iter_mut().rev().find(|m| m.1 == ri)
                        {
                            marco
                                .2
                                .push(String::from_utf8_lossy(&nombre).into_owned());
                        }
                    }
                }
                if let Some(ri) = reglas
                    .iter()
                    .position(|(n, _, _)| n.as_bytes() == nombre.as_slice())
                {
                    contadores[ri] += 1;
                    marcos.push((contadores[ri], ri, Vec::new()));
                }
                pila.push(nombre);
            }
            Ok(Event::Empty(e)) => {
                let nombre = e.name().as_ref().to_vec();
                if let Some(padre) = pila.last() {
                    if let Some(ri) = reglas
                        .iter()
                        .position(|(n, _, _)| n.as_bytes() == padre.as_slice())
                    {
                        if let Some(marco) =
                            marcos.iter_mut().rev().find(|m| m.1 == ri)
                        {
                            marco
                                .2
                                .push(String::from_utf8_lossy(&nombre).into_owned());
                        }
                    }
                }
                if let Some(ri) = reglas
                    .iter()
                    .position(|(n, _, _)| n.as_bytes() == nombre.as_slice())
                {
                    // Un padre vacío no tiene hijos: nada que validar.
                    contadores[ri] += 1;
                }
            }
            Ok(Event::End(e)) => {
                let nombre = e.name().as_ref().to_vec();
                if let Some(ri) = reglas
                    .iter()
                    .position(|(n, _, _)| n.as_bytes() == nombre.as_slice())
                {
                    if let Some((indice, _, hijos)) = marcos.pop() {
                        let (padre, orden, repetibles) = reglas[ri];
                        violaciones.extend(violaciones_hijos(
                            padre, indice, &hijos, orden, repetibles,
                        ));
                    }
                }
                pila.pop();
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        buf.clear();
    }
    violaciones
}

/// Violaciones de un solo padre: orden, duplicados y desconocidos.
/// `repetibles` son los hijos que el esquema admite más de una vez
/// (en `w:sectPr`: `headerReference` y `footerReference`).
fn violaciones_hijos(
    padre: &str,
    indice: usize,
    hijos: &[String],
    orden: &[&str],
    repetibles: &[&str],
) -> Vec<String> {
    let mut fuera: Vec<String> = Vec::new();
    let mut ultimo_rango: Option<usize> = None;
    let mut ultimo_nombre = String::new();
    let mut vistos: Vec<&str> = Vec::new();
    for hijo in hijos {
        match orden.iter().position(|n| *n == hijo) {
            None => {
                fuera.push(format!(
                    "{} #{}: <{}> no es hijo de {} según el esquema",
                    padre, indice, hijo, padre
                ));
            }
            Some(rango) => {
                // (R87) En w:tc el contenido (párrafos y tablas
                // anidadas) se mezcla libremente tras tcPr: solo
                // tcPr debe ir primero.
                let rango = if padre == "w:tc" && hijo != "w:tcPr" {
                    1
                } else {
                    rango
                };
                if vistos.contains(&hijo.as_str()) && !repetibles.contains(&hijo.as_str()) {
                    fuera.push(format!(
                        "{} #{}: <{}> duplicado (el esquema lo admite una sola vez)",
                        padre, indice, hijo
                    ));
                }
                vistos.push(hijo.as_str());
                if let Some(anterior) = ultimo_rango {
                    if rango < anterior {
                        fuera.push(format!(
                            "{} #{}: <{}> (posición {}) antes de <{}> (posición {})",
                            padre, indice, hijo, rango, ultimo_nombre, anterior
                        ));
                    }
                }
                if ultimo_rango.map(|a| rango >= a).unwrap_or(true) {
                    ultimo_rango = Some(rango);
                    ultimo_nombre = hijo.clone();
                }
            }
        }
    }
    fuera
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn tabla_sin_duplicados_y_con_los_cuatro_clave_en_orden() {
        let mut vistos = std::collections::HashSet::new();
        for nombre in ORDEN_PPR {
            assert!(vistos.insert(*nombre), "duplicado en ORDEN_PPR: {}", nombre);
        }
        assert_eq!(ORDEN_PPR.len(), 36);
        let (f, s, i, j) = (
            rango_ppr("w:framePr").unwrap(),
            rango_ppr("w:spacing").unwrap(),
            rango_ppr("w:ind").unwrap(),
            rango_ppr("w:jc").unwrap(),
        );
        assert!(f < s && s < i && i < j, "framePr < spacing < ind < jc");
    }

    #[test]
    fn constructor_ordena_aunque_se_añadan_desordenados() {
        // El orden en que el emisor calcula los hijos ya no importa.
        let xml = PPr::new()
            .con("w:jc", "<w:jc w:val=\"center\"/>")
            .con("w:ind", "<w:ind w:left=\"720\"/>")
            .con("w:spacing", "<w:spacing w:after=\"120\"/>")
            .con("w:framePr", "<w:framePr w:dropCap=\"drop\" w:lines=\"3\"/>")
            .con("w:pStyle", "<w:pStyle w:val=\"Heading1\"/>")
            .con("w:keepNext", "<w:keepNext/>")
            .con("w:pageBreakBefore", "<w:pageBreakBefore/>")
            .con("w:numPr", "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr>")
            .con("w:pBdr", "<w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"auto\"/></w:pBdr>")
            .con("w:shd", "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FF0000\"/>")
            .con("w:rPr", "<w:rPr><w:sz w:val=\"2\"/></w:rPr>")
            .a_xml();
        let esperado = "<w:pPr><w:pStyle w:val=\"Heading1\"/><w:keepNext/><w:pageBreakBefore/><w:framePr w:dropCap=\"drop\" w:lines=\"3\"/><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"auto\"/></w:pBdr><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FF0000\"/><w:spacing w:after=\"120\"/><w:ind w:left=\"720\"/><w:jc w:val=\"center\"/><w:rPr><w:sz w:val=\"2\"/></w:rPr></w:pPr>";
        assert_eq!(xml, esperado);
    }

    #[test]
    fn constructor_ignora_hijos_vacios() {
        let xml = PPr::new()
            .con("w:jc", "")
            .con("w:spacing", "<w:spacing w:after=\"120\"/>")
            .a_xml();
        assert_eq!(xml, "<w:pPr><w:spacing w:after=\"120\"/></w:pPr>");
    }

    fn ppr_con(hijos: &str) -> String {
        format!("<w:document><w:body><w:p><w:pPr>{}</w:pPr><w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>", hijos)
    }

    #[test]
    fn validador_detecta_los_tres_casos_v041() {
        // 424 párrafos en v0.41: ind antes de spacing.
        let v = validar_orden_ppr(&ppr_con(
            "<w:ind w:left=\"720\"/><w:spacing w:after=\"120\"/>",
        ));
        assert_eq!(v.len(), 1);
        assert!(v[0].contains("w:ind") && v[0].contains("w:spacing"), "{}", v[0]);
        // 19 párrafos en v0.41: jc antes de ind.
        let v = validar_orden_ppr(&ppr_con(
            "<w:jc w:val=\"center\"/><w:ind w:left=\"720\"/>",
        ));
        assert_eq!(v.len(), 1);
        assert!(v[0].contains("w:jc") && v[0].contains("w:ind"), "{}", v[0]);
        // 3 párrafos en v0.41: ind antes de framePr.
        let v = validar_orden_ppr(&ppr_con(
            "<w:ind w:left=\"720\"/><w:framePr w:dropCap=\"drop\" w:lines=\"3\"/>",
        ));
        assert_eq!(v.len(), 1);
        assert!(v[0].contains("w:ind") && v[0].contains("w:framePr"), "{}", v[0]);
    }

    #[test]
    fn validador_detecta_keepnext_tras_pagebreakbefore_y_duplicados() {
        // keepNext (1) tras pageBreakBefore (3): el orden de la racha
        // de portadores fusionados en v0.41.
        let v = validar_orden_ppr(&ppr_con(
            "<w:pageBreakBefore/><w:keepNext/><w:spacing w:after=\"0\"/>",
        ));
        assert_eq!(v.len(), 1, "{:?}", v);
        // Dos w:ind en un mismo pPr (sangría izquierda y derecha
        // emitidas como dos elementos en v0.41).
        let v = validar_orden_ppr(&ppr_con(
            "<w:ind w:right=\"720\"/><w:ind w:left=\"360\"/>",
        ));
        assert_eq!(v.len(), 1, "{:?}", v);
        assert!(v[0].contains("duplicado"), "{}", v[0]);
    }

    #[test]
    fn validador_acepta_ppr_correcto_y_no_confunde_hijos_de_rpr() {
        // Secuencia completa en orden, con rPr y sectPr al final.
        let v = validar_orden_ppr(&ppr_con(
            "<w:pStyle w:val=\"Heading1\"/><w:keepNext/><w:pageBreakBefore/><w:framePr w:dropCap=\"drop\" w:lines=\"3\"/><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"auto\"/></w:pBdr><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FF0000\"/><w:spacing w:after=\"120\"/><w:ind w:left=\"720\"/><w:jc w:val=\"center\"/><w:rPr><w:sz w:val=\"2\"/></w:rPr><w:sectPr><w:type w:val=\"nextPage\"/></w:sectPr>",
        ));
        assert!(v.is_empty(), "{:?}", v);
        // Los hijos de rPr (sz) no son hijos del pPr.
        let v = validar_orden_ppr(&ppr_con(
            "<w:spacing w:after=\"0\" w:before=\"0\" w:line=\"20\" w:lineRule=\"exact\"/><w:rPr><w:sz w:val=\"2\"/></w:rPr>",
        ));
        assert!(v.is_empty(), "{:?}", v);
        // Fragmento de styles.xml: keepNext antes de spacing.
        let estilos = "<w:styles><w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:pPr><w:keepNext/><w:spacing w:before=\"240\" w:after=\"120\"/></w:pPr></w:style></w:styles>";
        assert!(validar_orden_ppr(estilos).is_empty());
        // Fragmento de numbering.xml: tabs antes de ind.
        let numbering = "<w:numbering><w:lvl w:ilvl=\"0\"><w:pPr><w:tabs><w:tab w:val=\"num\" w:pos=\"720\"/></w:tabs><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl></w:numbering>";
        assert!(validar_orden_ppr(numbering).is_empty());
    }

    #[test]
    fn validador_senala_hijo_desconocido() {
        let v = validar_orden_ppr(&ppr_con("<w:spacing w:after=\"120\"/><w:inventado/>"));
        assert_eq!(v.len(), 1, "{:?}", v);
        assert!(v[0].contains("w:inventado"), "{}", v[0]);
    }

    // (v0.43, punto 10) Las cinco violaciones reales fuera de pPr que
    // había en v0.42, cada una con su caso mínimo.
    #[test]
    fn validador_rpr_detecta_lang_primero_y_u_antes_de_strike() {
        // v0.42: lang primero y u antes de strike.
        let xml = "<w:document><w:body><w:p><w:r><w:rPr><w:lang w:val=\"en-US\"/><w:rFonts w:ascii=\"Garamond\" w:hAnsi=\"Garamond\" w:cs=\"Garamond\"/><w:u w:val=\"single\"/><w:strike/></w:rPr><w:t>x</w:t></w:r></w:p></w:body></w:document>";
        let v = validar_orden_rpr(xml);
        // Tres: rFonts, u y strike van tras lang (posición 35) y cada
        // uno es menor que el máximo visto; el validador señala cada
        // hijo fuera de sitio, no solo el primero.
        assert_eq!(v.len(), 3, "{:?}", v);
        // En orden, no hay violaciones.
        let xml = "<w:document><w:body><w:p><w:r><w:rPr><w:rFonts w:ascii=\"Garamond\" w:hAnsi=\"Garamond\" w:cs=\"Garamond\"/><w:b/><w:strike/><w:color w:val=\"FF0000\"/><w:sz w:val=\"21\"/><w:szCs w:val=\"21\"/><w:highlight w:val=\"yellow\"/><w:u w:val=\"single\"/><w:vertAlign w:val=\"superscript\"/><w:lang w:val=\"en-US\"/></w:rPr><w:t>x</w:t></w:r></w:p></w:body></w:document>";
        assert!(validar_orden_rpr(xml).is_empty(), "{:?}", validar_orden_rpr(xml));
    }

    #[test]
    fn validador_tblpr_detecta_cellmar_antes_de_bordes() {
        let xml = "<w:document><w:body><w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"9000\" w:type=\"dxa\"/><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/></w:tblCellMar><w:tblBorders><w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"BFBFBF\"/></w:tblBorders><w:tblLayout w:type=\"fixed\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"9000\"/></w:tblGrid></w:tbl></w:body></w:document>";
        let v = validar_orden_tblpr(xml);
        // Dos: tblBorders y tblLayout van tras tblCellMar (posición
        // 13) y ambos son menores que ese máximo.
        assert_eq!(v.len(), 2, "{:?}", v);
        assert!(v[0].contains("w:tblBorders"), "{}", v[0]);
        let xml = "<w:document><w:body><w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"9000\" w:type=\"dxa\"/><w:tblInd w:w=\"100\" w:type=\"dxa\"/><w:tblBorders><w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"BFBFBF\"/></w:tblBorders><w:tblLayout w:type=\"fixed\"/><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tblGrid><w:gridCol w:w=\"9000\"/></w:tblGrid></w:tbl></w:body></w:document>";
        assert!(validar_orden_tblpr(xml).is_empty());
    }

    #[test]
    fn validador_trpr_detecta_tblheader_antes_de_cantsplit() {
        let xml = "<w:document><w:body><w:tbl><w:tr><w:trPr><w:tblHeader w:val=\"true\"/><w:cantSplit w:val=\"true\"/></w:trPr></w:tr></w:tbl></w:body></w:document>";
        let v = validar_orden_trpr(xml);
        assert_eq!(v.len(), 1, "{:?}", v);
        let xml = "<w:document><w:body><w:tbl><w:tr><w:trPr><w:cantSplit w:val=\"true\"/><w:tblHeader w:val=\"true\"/></w:trPr></w:tr></w:tbl></w:body></w:document>";
        assert!(validar_orden_trpr(xml).is_empty());
    }

    #[test]
    fn validador_tcpr_detecta_shd_antes_de_bordes() {
        let xml = "<w:document><w:body><w:tbl><w:tr><w:tc><w:tcPr><w:tcW w:w=\"1000\" w:type=\"dxa\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FF0000\"/><w:tcBorders><w:top w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/></w:tcBorders><w:tcMar><w:top w:w=\"0\" w:type=\"dxa\"/></w:tcMar></w:tcPr></w:tc></w:tr></w:tbl></w:body></w:document>";
        let v = validar_orden_tcpr(xml);
        assert_eq!(v.len(), 1, "{:?}", v);
        let xml = "<w:document><w:body><w:tbl><w:tr><w:tc><w:tcPr><w:tcW w:w=\"1000\" w:type=\"dxa\"/><w:tcBorders><w:top w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/></w:tcBorders><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FF0000\"/><w:tcMar><w:top w:w=\"0\" w:type=\"dxa\"/></w:tcMar></w:tcPr></w:tc></w:tr></w:tbl></w:body></w:document>";
        assert!(validar_orden_tcpr(xml).is_empty());
    }

    #[test]
    fn validador_sectpr_detecta_cols_antes_de_pgmar_y_admite_referencias_repetidas() {
        // v0.42: cols antes de pgMar y de pgNumType en el sectPr final.
        let xml = "<w:document><w:body><w:p><w:pPr><w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:cols w:num=\"2\" w:space=\"347\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/><w:pgNumType w:fmt=\"decimal\" w:start=\"15\"/></w:sectPr></w:pPr></w:p></w:body></w:document>";
        let v = validar_orden_sectpr(xml);
        assert_eq!(v.len(), 2, "{:?}", v);
        // En orden, con headerReference y footerReference repetidos
        // (default + first + even): sin violaciones.
        let xml = "<w:document><w:body><w:p><w:pPr><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId5\"/><w:headerReference w:type=\"first\" r:id=\"rId6\"/><w:footerReference w:type=\"default\" r:id=\"rId7\"/><w:footerReference w:type=\"even\" r:id=\"rId8\"/><w:type w:val=\"nextPage\"/><w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/><w:pgNumType w:fmt=\"decimal\" w:start=\"15\"/><w:cols w:num=\"2\" w:space=\"347\"/><w:titlePg/></w:sectPr></w:pPr></w:p></w:body></w:document>";
        assert!(validar_orden_sectpr(xml).is_empty(), "{:?}", validar_orden_sectpr(xml));
    }

    #[test]
    fn validador_documento_revisa_los_seis_padres_en_una_pasada() {
        // pPr bien, rPr mal, sectPr bien: una sola violación, del rPr.
        let xml = "<w:document><w:body><w:p><w:pPr><w:spacing w:after=\"120\"/><w:rPr><w:sz w:val=\"2\"/></w:rPr><w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:pPr><w:r><w:rPr><w:lang w:val=\"en-US\"/><w:sz w:val=\"21\"/></w:rPr><w:t>x</w:t></w:r></w:p></w:body></w:document>";
        let v = validar_orden_documento(xml);
        assert_eq!(v.len(), 1, "{:?}", v);
        assert!(v[0].contains("w:rPr") && v[0].contains("w:lang"), "{}", v[0]);
    }

    #[test]
    fn r87_partes_principales_en_orden() {
        // Tabla, numeración, estilos y ancla en orden del esquema.
        let bueno = "<w:document><w:body><w:tbl><w:tblPr/><w:tblGrid/><w:tr><w:trPr/><w:tc><w:tcPr/><w:p/><w:tbl><w:tblPr/><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p><w:r><w:drawing><wp:anchor><wp:simplePos/><wp:positionH/><wp:positionV/><wp:extent/><wp:wrapNone/><wp:docPr/><a:graphic><a:graphicData><wps:wsp><wps:cNvPr/><wps:cNvSpPr/><wps:spPr><a:xfrm/><a:prstGeom/><a:noFill/><a:ln><a:solidFill/><a:prstDash/></a:ln></wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r></w:p></w:body></w:document>";
        assert!(validar_orden_documento(bueno).is_empty(), "{:?}", validar_orden_documento(bueno));
        let numbering = "<w:numbering><w:abstractNum><w:multiLevelType/><w:lvl><w:start/><w:numFmt/><w:lvlText/><w:lvlJc/><w:pPr/><w:rPr/></w:lvl></w:abstractNum><w:num><w:abstractNumId/><w:lvlOverride><w:startOverride/></w:lvlOverride></w:num></w:numbering>";
        assert!(validar_orden_documento(numbering).is_empty(), "{:?}", validar_orden_documento(numbering));
        let styles = "<w:styles><w:docDefaults/><w:style><w:name/><w:basedOn/><w:next/><w:qFormat/><w:pPr/><w:rPr/></w:style><w:style><w:name/></w:style></w:styles>";
        assert!(validar_orden_documento(styles).is_empty(), "{:?}", validar_orden_documento(styles));
        // Fuera de orden: tr antes de tblGrid, num antes de
        // abstractNum, extent antes de positionH, prstDash antes
        // del relleno de la línea.
        for malo in [
            "<w:tbl><w:tr><w:tc><w:p/></w:tc></w:tr><w:tblGrid/></w:tbl>",
            "<w:numbering><w:num><w:abstractNumId/></w:num><w:abstractNum/></w:numbering>",
            "<wp:anchor><wp:extent/><wp:positionH/></wp:anchor>",
            "<a:spPr><a:ln><a:prstDash/><a:solidFill/></a:ln></a:spPr>",
            "<w:tc><w:p/><w:tcPr/></w:tc>",
        ] {
            assert!(!validar_orden_documento(malo).is_empty(), "sin violación: {malo}");
        }
    }

    #[test]
    fn validador_wsp_detecta_bodypr_antes_de_txbx() {
        // v0.75: bodyPr antes de txbx en toda forma con texto.
        let malo = "<w:document><w:body><w:p><w:r><w:drawing><a:graphic><a:graphicData><wps:wsp><wps:cNvPr id=\"1\" name=\"Forma 1\"/><wps:cNvSpPr txBox=\"1\"/><wps:spPr/><wps:style/><wps:bodyPr/><wps:txbx><w:txbxContent><w:p><w:r><w:t>Nombre</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></w:drawing></w:r></w:p></w:body></w:document>";
        let v = validar_orden_wsp(malo);
        assert_eq!(v.len(), 1, "{:?}", v);
        assert!(v[0].contains("wps:txbx") && v[0].contains("wps:bodyPr"), "{}", v[0]);
        // La puerta del documento también lo ve.
        assert_eq!(validar_orden_documento(malo).len(), 1);
        // Orden del esquema: sin violaciones (con y sin style).
        let bueno = malo.replace("<wps:bodyPr/><wps:txbx>", "<wps:txbx>").replace("</wps:txbx></wps:wsp>", "</wps:txbx><wps:bodyPr/></wps:wsp>");
        assert!(validar_orden_wsp(&bueno).is_empty(), "{:?}", validar_orden_wsp(&bueno));
        let sin_style = bueno.replace("<wps:style/>", "");
        assert!(validar_orden_wsp(&sin_style).is_empty());
        // Forma sin texto: bodyPr solo al final, válido.
        let vacia = "<wps:wsp><wps:cNvPr id=\"2\" name=\"Forma 2\"/><wps:cNvSpPr/><wps:spPr/><wps:style/><wps:bodyPr/></wps:wsp>";
        assert!(validar_orden_wsp(vacia).is_empty());
    }
}
