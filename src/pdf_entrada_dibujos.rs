//! Pdf entrada dibujos (v0.41, punto 5).
//!
//! Código movido sin cambios desde src/pdf_entrada.rs; solo
//! cambia la visibilidad a `pub(crate)` y los imports.

use crate::config::{Config, ModoSalida};
use crate::pdf_entrada::{Degradado, DibujoVectorial, FormaNativa, Fragmento, ImagenExtraida, ReglaHorizontal, ReglaVertical, Relleno};

/// Un elemento del trazado actual, en coordenadas de página (y arriba).
#[derive(Debug, Clone)]
pub(crate) enum Trazo {
    /// Segmento de (x0, y0) a (x1, y1).
    Linea((f32, f32), (f32, f32)),
    /// Rectángulo (x0, y0) esquina inferior-izquierda, (x1, y1) superior-derecha.
    Rect(f32, f32, f32, f32),
}

/// Distancia entre dos puntos.
pub(crate) fn dist_puntos(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// True si todos los puntos están sobre la misma recta (tolerancia en
/// puntos): el primer y último punto distinto definen la recta.
pub(crate) fn puntos_colineales(p: &[(f32, f32)], tol: f32) -> bool {
    let a = p[0];
    let mut b = None;
    for q in &p[1..] {
        if dist_puntos(a, *q) > 0.5 {
            b = Some(*q);
            break;
        }
    }
    let b = match b {
        Some(v) => v,
        None => return false,
    };
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.5 {
        return false;
    }
    p.iter()
        .all(|q| ((q.0 - a.0) * dy - (q.1 - a.1) * dx).abs() / len <= tol)
}

/// True si 4 puntos (en orden) forman un rectángulo: ángulos rectos
/// (producto escalar ~0, tolerancia 8%) y lados opuestos iguales.
pub(crate) fn es_rectangulo(p: &[(f32, f32)]) -> bool {
    if p.len() != 4 {
        return false;
    }
    let lado = |i: usize, j: usize| (p[j].0 - p[i].0, p[j].1 - p[i].1);
    let norma = |v: (f32, f32)| (v.0 * v.0 + v.1 * v.1).sqrt();
    let lados = [lado(0, 1), lado(1, 2), lado(2, 3), lado(3, 0)];
    if lados.iter().any(|v| norma(*v) < 2.0) {
        return false;
    }
    for i in 0..4 {
        let a = lados[i];
        let b = lados[(i + 1) % 4];
        if (a.0 * b.0 + a.1 * b.1).abs() > 0.08 * norma(a) * norma(b) {
            return false;
        }
    }
    (norma(lados[0]) - norma(lados[2])).abs() <= 1.0
        && (norma(lados[1]) - norma(lados[3])).abs() <= 1.0
}

/// True si los puntos encajan en una elipse: se toma la caja
/// envolvente como elipse y cada punto debe cumplir
/// ((x-cx)/rx)^2 + ((y-cy)/ry)^2 = 1 con tolerancia 0.08.
/// Una elipse de PowerPoint llega como 4 curvas Bézier aplanadas a
/// muchos puntos; si no encaja con seguridad, no es elipse.
pub(crate) fn encaja_elipse(p: &[(f32, f32)]) -> bool {
    if p.len() < 16 {
        return false;
    }
    let (mut x0, mut y0) = (f32::INFINITY, f32::INFINITY);
    let (mut x1, mut y1) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for q in p {
        x0 = x0.min(q.0);
        y0 = y0.min(q.1);
        x1 = x1.max(q.0);
        y1 = y1.max(q.1);
    }
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (rx, ry) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
    if rx < 2.0 || ry < 2.0 {
        return false;
    }
    p.iter().all(|q| {
        let v = ((q.0 - cx) / rx).powi(2) + ((q.1 - cy) / ry).powi(2);
        (v - 1.0).abs() <= 0.08
    })
}

/// (v0.73, R59; v0.94, R145) Radio de esquina medido de un
/// contorno redondeado: si TODOS los puntos caen sobre un lado
/// recto o sobre el arco de su esquina (±0,6 pt) con un mismo
/// radio, devuelve ese radio en pt. Abstención (None) ante
/// cualquier duda. `pts` sin el punto de cierre repetido y en
/// coordenadas de la caja (0..ancho, 0..alto). Se exige evidencia
/// de arco en las cuatro esquinas para no redondear un rectángulo
/// de esquinas vivas, y se elige el radio de menor desviación.
pub(crate) fn radio_esquina_medida(pts: &[(f32, f32)], ancho: f32, alto: f32) -> Option<f32> {
    const TOL: f32 = 0.6;
    if pts.len() < 12 || ancho <= 2.0 || alto <= 2.0 {
        return None;
    }
    // La caja declarada debe ser la envolvente real del contorno.
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in pts {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    if x0.abs() > TOL || y0.abs() > TOL || (x1 - ancho).abs() > TOL || (y1 - alto).abs() > TOL {
        return None;
    }
    // Evidencia de arco: puntos que no están sobre ningún lado,
    // repartidos en las cuatro esquinas.
    let mut esquinas = [0usize; 4];
    for &(x, y) in pts {
        if x > TOL && x < ancho - TOL && y > TOL && y < alto - TOL {
            let i = (x > ancho / 2.0) as usize + 2 * (y > alto / 2.0) as usize;
            esquinas[i] += 1;
        }
    }
    if esquinas.iter().any(|&n| n == 0) || esquinas.iter().sum::<usize>() < 8 {
        return None;
    }
    // Desviación máxima de los puntos para un radio candidato:
    // en zona de esquina, distancia al arco; fuera, distancia al
    // lado más cercano.
    let desviacion = |r: f32| -> f32 {
        let mut peor = 0.0_f32;
        for &(x, y) in pts {
            let en_x = x < r - TOL || x > ancho - r + TOL;
            let en_y = y < r - TOL || y > alto - r + TOL;
            let d = if en_x && en_y {
                let cx = if x < ancho / 2.0 { r } else { ancho - r };
                let cy = if y < alto / 2.0 { r } else { alto - r };
                (((x - cx).powi(2) + (y - cy).powi(2)).sqrt() - r).abs()
            } else {
                x.min(ancho - x).min(y).min(alto - y).abs()
            };
            peor = peor.max(d);
            if peor > TOL {
                break;
            }
        }
        peor
    };
    let r_max = ancho.min(alto) / 2.0;
    if r_max < 1.0 {
        return None;
    }
    // Barrido grueso (0,25 pt) y refinado (±0,25 en pasos de
    // 0,05) alrededor del mejor: el radio que menos se desvía.
    let mut mejor: Option<(f32, f32)> = None; // (desviación, radio)
    let mut r = 1.0_f32;
    while r <= r_max + 0.01 {
        let d = desviacion(r.min(r_max));
        if d <= TOL && mejor.is_none_or(|(bd, _)| d < bd) {
            mejor = Some((d, r.min(r_max)));
        }
        r += 0.25;
    }
    let (_, r_grueso) = mejor?;
    let mut r = (r_grueso - 0.25).max(0.5);
    while r <= (r_grueso + 0.25).min(r_max) + 0.001 {
        let d = desviacion(r);
        if d <= TOL && mejor.is_none_or(|(bd, _)| d < bd - 0.001) {
            mejor = Some((d, r));
        }
        r += 0.05;
    }
    mejor.map(|(_, r)| r)
}

/// (v0.74, R69) Escalera de sustitución a formas predefinidas:
/// qué pasa — una forma libre custGeom se ve bien pero no es la
/// forma editable de Word (no se le cambia el radio ni el tipo
/// desde la galería); por qué — el PDF trae el contorno, no el
/// tipo. Regla general: si el contorno encaja con una forma
/// predefinida dentro de tolerancia medida, se emite el preset
/// equivalente con su ajuste, conservando color de fondo, color
/// y grosor de contorno y texto dentro (todo eso vive fuera de
/// la geometría, en el mismo wps:wsp). Si ninguna encaja, forma
/// libre como hoy; imagen solo último recurso declarado (R44).
/// La pastilla (R59) es el rectángulo redondeado: preset
/// roundRect con adj = radio / lado menor (en 100000avos, tope
/// 50000 = estadio). Antes salía custGeom de 4 lados + 4 arcos
/// (v0.73); el preset es la misma silueta y editable como forma.

/// True si el camino es un rectángulo de esquinas redondeadas: la
/// caja se llena casi entera (área del polígono ≥ 85% de la caja),
/// los cuatro lados tienen un tramo recto que cubre ≥ 30% del lado
/// y ninguna esquina de la caja tiene un punto a menos de 0,5 pt
/// (el arco recorta la esquina). Un roundRect de reportlab llega
/// como 4 arcos Bézier aplanados a 16 segmentos cada uno (≈ 68
/// puntos); sin esta regla caía en None y se rasterizaba a PNG.
/// Una elipse no pasa (no tiene tramos rectos en los lados), por
/// eso se comprueba después de encaja_elipse. Solo rectángulos
/// con lados paralelos a los ejes; un estadio (extremos totalmente
/// redondos, sin tramo recto) queda fuera, como límite declarado.
pub(crate) fn es_rectangulo_redondeado(p: &[(f32, f32)]) -> bool {
    if p.len() < 8 {
        return false;
    }
    let (mut x0, mut y0) = (f32::INFINITY, f32::INFINITY);
    let (mut x1, mut y1) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for q in p {
        x0 = x0.min(q.0);
        y0 = y0.min(q.1);
        x1 = x1.max(q.0);
        y1 = y1.max(q.1);
    }
    let (w, h) = (x1 - x0, y1 - y0);
    if w < 4.0 || h < 4.0 {
        return false;
    }
    let mut area = 0.0f32;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        area += a.0 * b.1 - b.0 * a.1;
    }
    if area.abs() / 2.0 < 0.85 * w * h {
        return false;
    }
    // Tramo recto en cada lado: puntos sobre el lado que cubren
    // al menos el 30% de su longitud.
    let tramo = |fijo: f32, por_x: bool, de: f32, a: f32| -> bool {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for q in p {
            let (f, v) = if por_x { (q.0, q.1) } else { (q.1, q.0) };
            if (f - fijo).abs() <= 0.5 {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        hi - lo >= 0.3 * (a - de)
    };
    if !tramo(x0, true, y0, y1)
        || !tramo(x1, true, y0, y1)
        || !tramo(y0, false, x0, x1)
        || !tramo(y1, false, x0, x1)
    {
        return false;
    }
    for (cx, cy) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
        if p.iter().any(|q| dist_puntos(*q, (cx, cy)) < 0.5) {
            return false;
        }
    }
    true
}

/// (v0.66, R46) Geometría de una elipse girada: ejes principales
/// (PCA) de los puntos. Devuelve (ángulo en grados del eje mayor
/// respecto a +x, semieje mayor, semieje menor) si los puntos
/// encajan en esa elipse con tolerancia 0,08, como encaja_elipse.
pub(crate) fn geometria_elipse(p: &[(f32, f32)]) -> Option<(f32, f32, f32)> {
    if p.len() < 16 {
        return None;
    }
    let n = p.len() as f32;
    let (mx, my) = (
        p.iter().map(|q| q.0).sum::<f32>() / n,
        p.iter().map(|q| q.1).sum::<f32>() / n,
    );
    let (mut sxx, mut syy, mut sxy) = (0.0f32, 0.0f32, 0.0f32);
    for q in p {
        let (dx, dy) = (q.0 - mx, q.1 - my);
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    // Ángulo del eje principal de la covarianza.
    let ang = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let (ca, sa) = (ang.cos(), ang.sin());
    let (mut ru, mut rv) = (0.0f32, 0.0f32);
    let proy: Vec<(f32, f32)> = p
        .iter()
        .map(|q| {
            let (dx, dy) = (q.0 - mx, q.1 - my);
            let u = dx * ca + dy * sa;
            let v = -dx * sa + dy * ca;
            ru = ru.max(u.abs());
            rv = rv.max(v.abs());
            (u, v)
        })
        .collect();
    if ru < 2.0 || rv < 2.0 {
        return None;
    }
    let encaja = proy.iter().all(|(u, v)| {
        let t = (u / ru).powi(2) + (v / rv).powi(2);
        (t - 1.0).abs() <= 0.08
    });
    if encaja {
        Some((ang.to_degrees(), ru, rv))
    } else {
        None
    }
}

/// Clasifica un dibujo por sus polilíneas (coordenadas locales, y
/// hacia abajo) como forma nativa de Word (v0.10, regla híbrida):
/// línea, rectángulo, triángulo o elipse. Cualquier otra cosa
/// (curvas, llaves, formas libres) devuelve None y va como imagen.
/// Ante la duda, imagen.
/// Agrupa los dibujos de vectores densos de una página en UNA sola
/// vía, en dos fases (v0.15 + v0.42, punto 1). Fase 1 (v0.15,
/// Paquete C): los mapas y los papers densos traen miles de trazos
/// sueltos (GeoTopo: 10.174 dibujos + 1.673 formas nativas en 117
/// páginas; arXiv 2404: 1.163 formas) que salen como miles de
/// imágenes/formas en el Word. Los trazos cercanos (hueco entre cajas
/// <= 20 pt) con los mismos atributos de pintura (color y grosor de
/// trazo, color de relleno, con/sin trazo y con/sin relleno) se unen
/// en racimos (union-find por barrido en x); un racimo de 20 o más
/// dibujos se emite como UN solo dibujo rasterizado en la caja unión,
/// con sus subcaminos desplazados a coordenadas locales de esa caja.
/// Los racimos pequeños y los dibujos sueltos pasan tal cual, y no se
/// agrupan: los rectángulos (posibles bordes de cuadro de texto) ni
/// los dibujos de más de 100 pt de lado (reglas largas, ejes). La
/// forma nativa del racimo es None (siempre imagen): el rasterizador
/// usa un solo color y grosor por dibujo, y el racimo los comparte.
/// Fase 2 (v0.42): los logos y emblemas multicolor, que la fase 1
/// parte en subracimos por clave de pintura (la corona del CSIC: 24
/// piezas en 5 claves, la mayor de 9; el escudo del Ministerio: 57
/// piezas en 7 claves) y nunca llegan a 20 por clave. Se agrupa por
/// proximidad IGNORANDO la pintura, pero solo racimos muy densos y
/// pequeños, sin texto dentro (ver agrupar_logos_multicolor); el
/// racimo guarda a sus miembros y el rasterizador pinta cada uno con
/// su propio color y grosor. Un logo ya formado en la fase 1 no se
/// vuelve a agrupar: la fase 2 trabaja sobre la salida de la fase 1.
/// Fase 3 (v0.52, W2): los dibujos compuestos multicolor — un mockup
/// de teléfono, un diagrama con piezas de muchos colores — que la fase
/// 1 parte por clave de pintura y la fase 2 rechaza por grandes (su
/// caja unión supera 150 pt) o por llevar texto dentro (los rótulos
/// del mockup). Se agrupa por proximidad IGNORANDO la pintura, pero
/// solo racimos DENSOS: 12 o más piezas de CUALQUIER forma (incluidas
/// las nativas: el marco de un mockup es un Rectangulo y sus barras
/// de texto falso son Triangulos; una forma nativa suelta sigue
/// siendo forma de Word porque a su alrededor no se forma ningún
/// racimo — el demo de formas, con 4 piezas, no se toca), hueco entre
/// cajas <= 20 pt, caja unión de lados <= 500 pt, y cobertura >= 0,5
/// (la suma de las áreas de las cajas de las piezas cubre al menos la
/// mitad de la caja unión: un mockup es una zona casi opaca; un
/// diagrama disperso no llega a 0,3). Sin guarda de texto dentro: los
/// rótulos del mockup siguen siendo texto (no forman parte de la
/// imagen; el rasterizador solo pinta las piezas). Los racimos
/// multicolor ya formados en la fase 2 no se absorben (absorberlos
/// los pintaría de un solo color); un racimo monocromo de la fase 1
/// sí puede entrar como pieza: es de una sola pintura y el
/// rasterizador lo pinta con ella. Ver agrupar_compuestos_multicolor.
/// Devuelve (dibujos efectivos, nº de dibujos agrupados, nº de
/// racimos), sumando las tres fases. No pierde contenido: cada trazo del
/// racimo se rasteriza en la imagen única, en su misma posición y con
/// su mismo color.
pub fn agrupar_dibujos_densos(
    dibujos: &[DibujoVectorial],
    fragmentos: &[Fragmento],
    config: &Config,
) -> (Vec<DibujoVectorial>, usize, usize) {
    let (intermedia, agrupados_1, racimos_1) = agrupar_densos_monocromo(dibujos, config);
    let (intermedia, agrupados_2, racimos_2) =
        agrupar_logos_multicolor(&intermedia, fragmentos);
    let (salida, agrupados_3, racimos_3) =
        agrupar_compuestos_multicolor(&intermedia, config);
    // (v0.72, R57) Fase 4: descomponer el racimo en formas libres
    // por rachas de pintura cuando cabe (ver descomponer_racimo).
    // Solo en modo fiel: en modo limpio las formas ancladas pasan a
    // en línea y las hermanas, que comparten la caja del racimo, se
    // apilarían ocupando cada una su altura entera; allí el racimo
    // sigue como una sola imagen en línea, como antes.
    let salida = if config.modo == ModoSalida::Fiel {
        let mut expandida: Vec<DibujoVectorial> = Vec::with_capacity(salida.len());
        for d in &salida {
            match descomponer_racimo(d, fragmentos) {
                Some(formas) => expandida.extend(formas),
                None => expandida.push(d.clone()),
            }
        }
        expandida
    } else {
        salida
    };
    (
        salida,
        agrupados_1 + agrupados_2 + agrupados_3,
        racimos_1 + racimos_2 + racimos_3,
    )
}

/// (v0.72, R57) Tope de puntos de un racimo descomponible en formas
/// libres. Medido en los controles: los racimos del PDF pesado que
/// rasterizaban traen 65–939 puntos (18 de 20; los otros dos, 35.107
/// y 35.684, son figuras densas), el árbol 10.298–12.878, Chromium
/// 12.444–29.666 y primaria (monocromo) 8.467–63.388. Con 16.000
/// entran el PDF pesado casi entero, el árbol y los mockups menores
/// de Chromium, y los racimos densos de mapas/papers (decenas de
/// miles de puntos) siguen como imagen, que es lo que protege al
/// documento de cientos de miles de nodos.
pub(crate) const MAX_PUNTOS_RACIMO_DESCOMPUESTO: usize = 16_000;
/// (v0.72, R57) Tope de formas resultantes de un racimo: medido,
/// las rachas de pintura de los controles van de 4 a 89 por racimo;
/// por encima, el racimo es un compuesto denso y sigue imagen.
pub(crate) const MAX_FORMAS_RACIMO: usize = 128;

/// (v0.72, R57) Descompone un racimo que hoy rasteriza entero
/// (forma=None: multicolor de las fases 2/3 o monocromo denso de la
/// fase 1 que no cabía en un custGeom) en formas libres nativas,
/// una por RACHA consecutiva de pintura en orden de dibujo: una
/// forma libre lleva una sola pintura, y agrupar por pintura sin
/// mirar el orden reordenaría las capas (medido: las pinturas se
/// entrelazan en todos los controles — marco, pantalla, botón,
/// pantalla —; las rachas superan a las pinturas siempre). Cada
/// forma comparte la caja del racimo y lleva sus subcaminos en
/// coordenadas locales de esa caja: posición y capas exactas, como
/// la imagen que sustituye. Una racha que supera el tope de un
/// custGeom (MAX_PUNTOS_FORMA_LIBRE) se parte en formas hermanas
/// consecutivas por subcaminos (misma pintura, mismo orden: no se
/// ve la costura). Devuelve None — el racimo sigue imagen — si no
/// es un racimo rasterizado, si supera los topes medidos, si un
/// subcamino solo no cabe en un custGeom (partirlo rompería su
/// cierre y su relleno) o si un miembro es a su vez un racimo
/// multicolor (no ocurre en las fases 2/3; ante la duda, imagen).
fn descomponer_racimo(
    d: &DibujoVectorial,
    fragmentos: &[Fragmento],
) -> Option<Vec<DibujoVectorial>> {
    if d.forma.is_some() {
        return None;
    }
    // Miembros en orden de dibujo; el monocromo es su propio único
    // miembro (una sola pintura, sus polilíneas ya locales).
    let miembros: Vec<&DibujoVectorial> = match &d.grupo_multicolor {
        Some(ms) => {
            if ms.iter().any(|m| m.grupo_multicolor.is_some()) {
                return None;
            }
            let mut v: Vec<&DibujoVectorial> = ms.iter().collect();
            v.sort_by_key(|m| m.orden);
            v
        }
        None => vec![d],
    };
    let clave = |m: &DibujoVectorial| {
        (
            m.color_trazo,
            m.grosor_pt.to_bits(),
            m.color_relleno,
            m.con_trazo,
            m.con_relleno,
        )
    };
    // Subcaminos por racha, ya en coordenadas locales de la caja
    // del racimo, con la pintura y el orden de la racha.
    struct Racha<'a> {
        pintura: &'a DibujoVectorial,
        orden: u32,
        subcaminos: Vec<Vec<(f32, f32)>>,
        puntos: usize,
        /// (v0.72, R58) Miembro que es una caja de diagrama (un
        /// subcamino cerrado de 30–320 × 12–90 pt): sale como forma
        /// propia con su caja, no como hermana del racimo, para que
        /// el nombre que lleva dentro pueda emitirse en su
        /// txbxContent y viaje con ella. El resto de miembros se
        /// agrupa por rachas con la caja del racimo.
        caja_propia: Option<(f32, f32, f32, f32)>,
    }
    let mut rachas: Vec<Racha> = Vec::new();
    let mut puntos_total = 0usize;
    for m in miembros {
        for poli in &m.polilineas {
            if poli.len() > MAX_PUNTOS_FORMA_LIBRE
                || poli.iter().any(|(x, y)| !x.is_finite() || !y.is_finite())
            {
                return None;
            }
            puntos_total += poli.len();
            // Tope duro: con cajas de diagrama propias se admite
            // hasta 4x (cada cápsula es una forma; el escritor la
            // reduce a roundRect). Sin cajas manda el tope R57,
            // aplicado abajo con el conteo de cajas.
            if puntos_total > 4 * MAX_PUNTOS_RACIMO_DESCOMPUESTO {
                return None;
            }
        }
        // (v0.76, R77) Racimo monocromo de cápsulas: qué pasa —
        // la fase 1 agrupa las cápsulas de una lámina (misma
        // pintura, cercanas) en UN dibujo sin grupo_multicolor,
        // con una polilínea cerrada por cápsula; por qué importa
        // — sin miembros no había cajas propias, el racimo
        // superaba el tope de puntos y salía como una sola
        // imagen con los nombres como párrafos aparte. Cada
        // subcamino cerrado de tamaño caja es una cápsula con su
        // caja propia (la palabra contenida la recoge luego
        // recoger_nombres_en_cajas, forma superior que la
        // contiene). La guarda de texto dentro se aplica abajo.
        if d.grupo_multicolor.is_none() && m.polilineas.len() >= 8 {
            let mut orden_poli = m.orden;
            for poli in &m.polilineas {
                orden_poli += 1;
                let (mut x0, mut y0, mut x1, mut y1) =
                    (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for &(x, y) in poli {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
                let cerrado = poli.len() >= 4
                    && ((poli[0].0 - poli[poli.len() - 1].0).powi(2)
                        + (poli[0].1 - poli[poli.len() - 1].1).powi(2))
                    .sqrt()
                        <= 0.05;
                let (ancho, alto) = (x1 - x0, y1 - y0);
                if cerrado
                    && (22.0..=320.0).contains(&ancho)
                    && (12.0..=90.0).contains(&alto)
                {
                    rachas.push(Racha {
                        pintura: m,
                        orden: orden_poli,
                        subcaminos: vec![
                            poli.iter().map(|(x, y)| (x - x0, y - y0)).collect(),
                        ],
                        puntos: poli.len(),
                        caja_propia: Some((d.x + x0, d.y + y0, ancho, alto)),
                    });
                } else {
                    match rachas.last_mut() {
                        Some(r) if r.caja_propia.is_none() => {
                            r.subcaminos.push(poli.clone());
                            r.puntos += poli.len();
                        }
                        _ => rachas.push(Racha {
                            pintura: m,
                            orden: orden_poli,
                            subcaminos: vec![poli.clone()],
                            puntos: poli.len(),
                            caja_propia: None,
                        }),
                    }
                }
            }
            continue;
        }
        let es_caja = d.grupo_multicolor.is_some()
            && m.polilineas.len() == 1
            && m.polilineas[0].len() >= 4
            && ((m.polilineas[0][0].0 - m.polilineas[0][m.polilineas[0].len() - 1].0).powi(2)
                + (m.polilineas[0][0].1 - m.polilineas[0][m.polilineas[0].len() - 1].1).powi(2))
            .sqrt()
                <= 0.05
            && (22.0..=320.0).contains(&m.ancho_pt)
            && (12.0..=90.0).contains(&m.alto_pt);
        if es_caja {
            let puntos_m: usize = m.polilineas.iter().map(|p| p.len()).sum();
            rachas.push(Racha {
                pintura: m,
                orden: m.orden,
                subcaminos: m.polilineas.clone(),
                puntos: puntos_m,
                caja_propia: Some((m.x, m.y, m.ancho_pt, m.alto_pt)),
            });
            continue;
        }
        let desplazados: Vec<Vec<(f32, f32)>> = m
            .polilineas
            .iter()
            .map(|poli| {
                poli.iter()
                    .map(|(x, y)| (m.x + x - d.x, m.y + y - d.y))
                    .collect()
            })
            .collect();
        let puntos_m: usize = desplazados.iter().map(|p| p.len()).sum();
        match rachas.last_mut() {
            Some(r) if r.caja_propia.is_none() && clave(r.pintura) == clave(m) => {
                r.subcaminos.extend(desplazados);
                r.puntos += puntos_m;
            }
            _ => rachas.push(Racha {
                pintura: m,
                orden: m.orden,
                subcaminos: desplazados,
                puntos: puntos_m,
                caja_propia: None,
            }),
        }
    }
    if rachas.is_empty() || puntos_total == 0 {
        return None;
    }
    // (v0.72, guarda medida) Solo se descompone el racimo denso
    // en puntos (> tope de un custGeom) con cajas de diagrama
    // (≥8 miembros-caja): es el que necesita formas individuales
    // para que cada nombre viva en su caja (R58). Descomponer
    // también los racimos pequeños de capturas (PDF pesado:
    // 65–939 puntos) regresaba la medición VERA (contención
    // 0→5, etiquetas sueltas 1→7, huecos 5→6, métrica 478→697)
    // sin ganancia visual medida: esos siguen imagen en v0.72 y
    // su descomposición queda para cuando VERA mida el grupo
    // descompuesto como la figura que sustituye.
    let cajas = rachas.iter().filter(|r| r.caja_propia.is_some()).count();
    if puntos_total <= MAX_PUNTOS_FORMA_LIBRE || cajas < 8 {
        return None;
    }
    if puntos_total > MAX_PUNTOS_RACIMO_DESCOMPUESTO && cajas < 8 {
        return None;
    }
    // (v0.76, R77) Guarda del monocromo: la mayoría de las cajas
    // debe llevar texto dentro (un nombre); un racimo de
    // polígonos cerrados sin rótulos (un mapa, un patrón) no es
    // una lámina de cápsulas y sigue como imagen.
    if d.grupo_multicolor.is_none() {
        let con_texto = rachas
            .iter()
            .filter_map(|r| r.caja_propia)
            .filter(|&(x, y, ancho, alto)| {
                fragmentos.iter().any(|f| {
                    if f.texto.trim().is_empty() {
                        return false;
                    }
                    let cx = f.x + f.ancho / 2.0;
                    let cy = f.y - f.tamano / 2.0;
                    cx >= x && cx <= x + ancho && cy >= y && cy <= y + alto
                })
            })
            .count();
        if con_texto * 2 < cajas {
            return None;
        }
    }
    // Una forma por racha, partida por subcaminos si la racha no
    // cabe en un custGeom.
    let mut formas: Vec<DibujoVectorial> = Vec::new();
    for r in rachas {
        let mut trozo: Vec<Vec<(f32, f32)>> = Vec::new();
        let mut puntos_trozo = 0usize;
        let cerrar = |trozo: &mut Vec<Vec<(f32, f32)>>,
                          formas: &mut Vec<DibujoVectorial>|
         -> Option<()> {
            if trozo.is_empty() {
                return Some(());
            }
            if formas.len() >= MAX_FORMAS_RACIMO {
                return None;
            }
            let (fx, fy, fancho, falto, de_racimo) = match r.caja_propia {
                Some((x, y, ancho, alto)) => (x, y, ancho, alto, false),
                None => (d.x, d.y, d.ancho_pt, d.alto_pt, true),
            };
            formas.push(DibujoVectorial {
                x: fx,
                y: fy,
                ancho_pt: fancho,
                alto_pt: falto,
                color_trazo: r.pintura.color_trazo,
                grosor_pt: r.pintura.grosor_pt,
                con_trazo: r.pintura.con_trazo,
                // Sin relleno pintado no hay relleno que emitir:
                // un color_relleno residual rellenaría los
                // subcaminos cerrados de la forma libre.
                color_relleno: if r.pintura.con_relleno {
                    r.pintura.color_relleno
                } else {
                    None
                },
                con_relleno: r.pintura.con_relleno,
                forma: Some(FormaNativa::Libre),
                polilineas: std::mem::take(trozo),
                orden: r.orden,
                rect_original: d.rect_original,
                grupo_multicolor: None,
                de_racimo,
                punteado: r.pintura.punteado,
            });
            Some(())
        };
        for poli in r.subcaminos {
            if puntos_trozo + poli.len() > MAX_PUNTOS_FORMA_LIBRE
                || trozo.len() >= MAX_SUBCAMINOS_FORMA_LIBRE
            {
                cerrar(&mut trozo, &mut formas)?;
                puntos_trozo = 0;
            }
            puntos_trozo += poli.len();
            trozo.push(poli);
        }
        cerrar(&mut trozo, &mut formas)?;
    }
    if formas.is_empty() {
        None
    } else {
        Some(formas)
    }
}

/// Fase 1 de agrupar_dibujos_densos (v0.15): racimos monocromos de
/// trazos cercanos con la misma pintura. Ver la documentación de
/// agrupar_dibujos_densos.
fn agrupar_densos_monocromo(
    dibujos: &[DibujoVectorial],
    config: &Config,
) -> (Vec<DibujoVectorial>, usize, usize) {
    // (v0.42) Umbrales en `Config` (antes consts locales de este fn).
    let n = dibujos.len();
    if n < config.dibujos_min_racimo {
        return (dibujos.to_vec(), 0, 0);
    }
    // Clave de pintura: solo se agrupan trazos que se pintan igual.
    let clave = |d: &DibujoVectorial| {
        (
            d.color_trazo,
            d.grosor_pt.to_bits(),
            d.color_relleno,
            d.con_trazo,
            d.con_relleno,
        )
    };
    let agrupable = |d: &DibujoVectorial| {
        d.forma != Some(FormaNativa::Rectangulo)
            && d.ancho_pt <= config.dibujos_max_lado_pt
            && d.alto_pt <= config.dibujos_max_lado_pt
    };
    // Union-find por barrido en x (los dibujos van ordenados por x0;
    // el barrido se detiene cuando el siguiente x0 queda a más del
    // umbral de la caja del actual).
    let mut padre: Vec<usize> = (0..n).collect();
    fn raiz(padre: &mut Vec<usize>, mut i: usize) -> usize {
        while padre[i] != i {
            padre[i] = padre[padre[i]];
            i = padre[i];
        }
        i
    }
    let mut orden: Vec<usize> = (0..n).collect();
    orden.sort_by(|&a, &b| {
        dibujos[a]
            .x
            .partial_cmp(&dibujos[b].x)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let hueco = |a: &DibujoVectorial, b: &DibujoVectorial| -> (f32, f32) {
        let gx = (a.x.max(b.x) - (a.x + a.ancho_pt).min(b.x + b.ancho_pt)).max(0.0);
        let gy = (a.y.max(b.y) - (a.y + a.alto_pt).min(b.y + b.alto_pt)).max(0.0);
        (gx, gy)
    };
    for ii in 0..n {
        let i = orden[ii];
        if !agrupable(&dibujos[i]) {
            continue;
        }
        let fin_x = dibujos[i].x + dibujos[i].ancho_pt + config.dibujos_umbral_pt;
        for jj in ii + 1..n {
            let j = orden[jj];
            if dibujos[j].x > fin_x {
                break;
            }
            if !agrupable(&dibujos[j]) || clave(&dibujos[i]) != clave(&dibujos[j]) {
                continue;
            }
            let (gx, gy) = hueco(&dibujos[i], &dibujos[j]);
            if gx <= config.dibujos_umbral_pt && gy <= config.dibujos_umbral_pt {
                let (ri, rj) = (raiz(&mut padre, i), raiz(&mut padre, j));
                if ri != rj {
                    padre[rj] = ri;
                }
            }
        }
    }
    // Racimos por raíz.
    let mut grupos: std::collections::HashMap<usize, Vec<usize>> =
        std::collections::HashMap::new();
    for i in 0..n {
        let r = raiz(&mut padre, i);
        grupos.entry(r).or_default().push(i);
    }
    let mut salida: Vec<DibujoVectorial> = Vec::new();
    let mut agrupados = 0usize;
    let mut racimos = 0usize;
    // Orden de salida: por el orden de dibujo mínimo del grupo, para
    // no alterar el orden de apilado de la página.
    let mut grupos_ord: Vec<Vec<usize>> = grupos.into_values().collect();
    grupos_ord.sort_by_key(|g| g.iter().map(|&i| dibujos[i].orden).min().unwrap_or(0));
    for g in grupos_ord {
        if g.len() >= config.dibujos_min_racimo && g.iter().all(|&i| agrupable(&dibujos[i])) {
            let x0 = g.iter().map(|&i| dibujos[i].x).fold(f32::INFINITY, f32::min);
            let y0 = g.iter().map(|&i| dibujos[i].y).fold(f32::INFINITY, f32::min);
            let x1 = g
                .iter()
                .map(|&i| dibujos[i].x + dibujos[i].ancho_pt)
                .fold(f32::NEG_INFINITY, f32::max);
            let y1 = g
                .iter()
                .map(|&i| dibujos[i].y + dibujos[i].alto_pt)
                .fold(f32::NEG_INFINITY, f32::max);
            let primero = &dibujos[g[0]];
            let mut polilineas: Vec<Vec<(f32, f32)>> = Vec::new();
            for &i in &g {
                let d = &dibujos[i];
                for poli in &d.polilineas {
                    polilineas.push(
                        poli.iter()
                            .map(|(x, y)| (d.x + x - x0, d.y + y - y0))
                            .collect(),
                    );
                }
            }
            salida.push(DibujoVectorial {
                x: x0,
                y: y0,
                ancho_pt: x1 - x0,
                alto_pt: y1 - y0,
                color_trazo: primero.color_trazo,
                grosor_pt: primero.grosor_pt,
                con_trazo: primero.con_trazo,
                color_relleno: primero.color_relleno,
                con_relleno: primero.con_relleno,
                // (v0.66, R44) Racimo monocromo: una sola pintura,
                // así que un custGeom lo representa entero si sus
                // puntos caben; si no, None y rasteriza como antes.
                forma: clasificar_forma(&polilineas),
                polilineas,
                orden: g.iter().map(|&i| dibujos[i].orden).min().unwrap_or(0),
                rect_original: None,
                grupo_multicolor: None,
                de_racimo: false,
            punteado: None,
            });
            agrupados += g.len();
            racimos += 1;
        } else {
            for &i in &g {
                salida.push(dibujos[i].clone());
            }
        }
    }
    (salida, agrupados, racimos)
}

/// Fase 2 de agrupar_dibujos_densos: agrupa los trazos diminutos
/// de un logo o emblema en una sola imagen (v0.42, punto 1). Solo la
/// llama agrupar_dibujos_densos, sobre la salida de la fase 1.
///
/// La fase 1 solo agrupa trazos con la MISMA pintura: un logo multicolor se parte en subgrupos por color
/// y ninguno llega a 20 piezas (la corona del CSIC: 24 piezas en 5
/// claves de pintura, la mayor de 9; el escudo del Ministerio: 57
/// piezas en 7 claves). Este pase agrupa SIN mirar la pintura,
/// pero solo racimos muy densos y pequeños, sin texto dentro:
/// - piezas no-Rectangulo (un rectángulo es un borde, un marco o un
///   fondo, nunca un trazo de logo) de lados <= 45 pt: la pieza
///   mayor medida de un logo es 41,5 pt (un trazo de la corona);
/// - hueco entre cajas <= 6 pt: las piezas de un logo se tocan o se
///   solapan (huecos medidos de 0 a 0,5 pt); el pase denso usa 20 pt
///   y con él se encadenaría toda la página;
/// - 12 o más piezas: la corona trae 24; el escudo, 30 tras el pase
///   denso (su subgrupo monocromo de 28 ya venía agrupado);
/// - caja unión de lados <= 150 pt: corona 47x20; escudo 39x42;
/// - ningún centro de fragmento de texto dentro de la caja unión:
///   un diagrama con rótulos dentro no es un logo (el rótulo
///   «MINISTERIO» queda a 7 pt del escudo y no entra).
/// En todo el Cosmos (230 páginas) solo se forman dos racimos: la
/// corona y el escudo; nada del cuerpo del libro se toca (la
/// simulación del pase sobre los volcados de extracción no forma
/// ningún otro racimo).
/// El racimo sale como UN DibujoVectorial forma=None con sus
/// miembros en `grupo_multicolor`: el rasterizador pinta cada
/// miembro con su color y la emisión (bloque_dibujo) lo coloca como
/// una sola imagen en la caja unión, anclada si la página es
/// panel/diapositiva. Devuelve (dibujos efectivos, nº de dibujos
/// agrupados, nº de racimos), como el pase denso.
fn agrupar_logos_multicolor(
    dibujos: &[DibujoVectorial],
    fragmentos: &[Fragmento],
) -> (Vec<DibujoVectorial>, usize, usize) {
    const MIN_PIEZAS_LOGO: usize = 12;
    const MAX_LADO_PIEZA_PT: f32 = 45.0;
    const MAX_LADO_REGION_PT: f32 = 150.0;
    const HUECO_LOGO_PT: f32 = 6.0;
    // Candidatos: piezas pequeñas que no son rectángulos.
    let candidatos: Vec<usize> = dibujos
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            d.forma != Some(FormaNativa::Rectangulo)
                && d.ancho_pt <= MAX_LADO_PIEZA_PT
                && d.alto_pt <= MAX_LADO_PIEZA_PT
        })
        .map(|(i, _)| i)
        .collect();
    let n = candidatos.len();
    if n < MIN_PIEZAS_LOGO {
        return (dibujos.to_vec(), 0, 0);
    }
    // Union-find por barrido en x (misma estructura que el pase
    // denso, pero sin clave de pintura: el logo es multicolor).
    let mut padre: Vec<usize> = (0..n).collect();
    fn raiz(padre: &mut Vec<usize>, mut i: usize) -> usize {
        while padre[i] != i {
            padre[i] = padre[padre[i]];
            i = padre[i];
        }
        i
    }
    let mut orden: Vec<usize> = (0..n).collect();
    orden.sort_by(|&a, &b| {
        dibujos[candidatos[a]]
            .x
            .partial_cmp(&dibujos[candidatos[b]].x)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let hueco = |a: &DibujoVectorial, b: &DibujoVectorial| -> (f32, f32) {
        let gx = (a.x.max(b.x) - (a.x + a.ancho_pt).min(b.x + b.ancho_pt)).max(0.0);
        let gy = (a.y.max(b.y) - (a.y + a.alto_pt).min(b.y + b.alto_pt)).max(0.0);
        (gx, gy)
    };
    for ii in 0..n {
        let i = orden[ii];
        let di = &dibujos[candidatos[i]];
        let fin_x = di.x + di.ancho_pt + HUECO_LOGO_PT;
        for jj in ii + 1..n {
            let j = orden[jj];
            let dj = &dibujos[candidatos[j]];
            if dj.x > fin_x {
                break;
            }
            let (gx, gy) = hueco(di, dj);
            if gx <= HUECO_LOGO_PT && gy <= HUECO_LOGO_PT {
                let (ri, rj) = (raiz(&mut padre, i), raiz(&mut padre, j));
                if ri != rj {
                    padre[rj] = ri;
                }
            }
        }
    }
    // Racimos por raíz, en orden de dibujo mínimo (para no alterar
    // el orden de apilado de la página).
    let mut grupos: std::collections::HashMap<usize, Vec<usize>> =
        std::collections::HashMap::new();
    for i in 0..n {
        let r = raiz(&mut padre, i);
        grupos.entry(r).or_default().push(candidatos[i]);
    }
    let mut grupos_ord: Vec<Vec<usize>> = grupos.into_values().collect();
    grupos_ord.sort_by_key(|g| g.iter().map(|&i| dibujos[i].orden).min().unwrap_or(0));
    // Salida ordenada por orden mínimo (como el pase denso): cada
    // racimo válido es un dibujo; lo demás pasa tal cual.
    let mut salida_ord: Vec<(u32, DibujoVectorial)> = Vec::new();
    let mut en_racimo = vec![false; dibujos.len()];
    let mut agrupados = 0usize;
    let mut racimos = 0usize;
    for g in grupos_ord {
        if g.len() < MIN_PIEZAS_LOGO {
            continue;
        }
        let x0 = g.iter().map(|&i| dibujos[i].x).fold(f32::INFINITY, f32::min);
        let y0 = g.iter().map(|&i| dibujos[i].y).fold(f32::INFINITY, f32::min);
        let x1 = g
            .iter()
            .map(|&i| dibujos[i].x + dibujos[i].ancho_pt)
            .fold(f32::NEG_INFINITY, f32::max);
        let y1 = g
            .iter()
            .map(|&i| dibujos[i].y + dibujos[i].alto_pt)
            .fold(f32::NEG_INFINITY, f32::max);
        if x1 - x0 > MAX_LADO_REGION_PT || y1 - y0 > MAX_LADO_REGION_PT {
            continue;
        }
        // Sin texto dentro: ningún centro de fragmento cae en la
        // caja unión (misma medida que el marco de grupo de figuras).
        let texto_dentro = fragmentos.iter().any(|f| {
            if f.texto.trim().is_empty() {
                return false;
            }
            let cx = f.x + f.ancho / 2.0;
            let cy = f.y - f.tamano / 2.0;
            cx >= x0 && cx <= x1 && cy >= y0 && cy <= y1
        });
        if texto_dentro {
            continue;
        }
        // (v0.43, punto 7) Absorber los Rectangulo totalmente dentro
        // de la unión del racimo: las 4 barras 3,4x17,8 pt bajo el
        // escudo del Ministerio son parte del logo, no marcos. Solo
        // si ambos lados <= 45 pt, relleno sólido, caja totalmente
        // dentro de la unión (no prolonga ningún borde) y el racimo
        // ya tiene >= 12 piezas no-Rectangulo (comprobado arriba).
        // La unión no cambia: los rectángulos están dentro de ella.
        let mut miembros = g.clone();
        for (j, d) in dibujos.iter().enumerate() {
            if en_racimo[j] || d.forma != Some(FormaNativa::Rectangulo) {
                continue;
            }
            if !d.con_relleno || d.color_relleno.is_none() {
                continue;
            }
            if d.ancho_pt > MAX_LADO_PIEZA_PT || d.alto_pt > MAX_LADO_PIEZA_PT {
                continue;
            }
            if d.x >= x0
                && d.y >= y0
                && d.x + d.ancho_pt <= x1
                && d.y + d.alto_pt <= y1
            {
                miembros.push(j);
            }
        }
        let primero = &dibujos[g[0]];
        let mut polilineas: Vec<Vec<(f32, f32)>> = Vec::new();
        for &i in &miembros {
            let d = &dibujos[i];
            for poli in &d.polilineas {
                polilineas.push(
                    poli.iter()
                        .map(|(x, y)| (d.x + x - x0, d.y + y - y0))
                        .collect(),
                );
            }
        }
        let orden_min = miembros
            .iter()
            .map(|&i| dibujos[i].orden)
            .min()
            .unwrap_or(0);
        for &i in &miembros {
            en_racimo[i] = true;
        }
        salida_ord.push((
            orden_min,
            DibujoVectorial {
                x: x0,
                y: y0,
                ancho_pt: x1 - x0,
                alto_pt: y1 - y0,
                color_trazo: primero.color_trazo,
                grosor_pt: primero.grosor_pt,
                con_trazo: primero.con_trazo,
                color_relleno: primero.color_relleno,
                con_relleno: primero.con_relleno,
                forma: None,
                polilineas,
                orden: orden_min,
                rect_original: None,
                grupo_multicolor: Some(
                    miembros.iter().map(|&i| dibujos[i].clone()).collect(),
                ),
                de_racimo: false,
            punteado: None,
            },
        ));
        agrupados += miembros.len();
        racimos += 1;
    }
    for (i, d) in dibujos.iter().enumerate() {
        if !en_racimo[i] {
            salida_ord.push((d.orden, d.clone()));
        }
    }
    salida_ord.sort_by_key(|(o, _)| *o);
    (
        salida_ord.into_iter().map(|(_, d)| d).collect(),
        agrupados,
        racimos,
    )
}

/// Fase 3 de agrupar_dibujos_densos: agrupa las piezas de un dibujo
/// compuesto multicolor en una sola imagen (v0.52, W2). Solo la llama
/// agrupar_dibujos_densos, sobre la salida de la fase 2.
///
/// La fase 1 solo agrupa trazos con la MISMA pintura y la fase 2 solo
/// racimos pequeños (caja unión <= 150 pt) y sin texto dentro: un
/// mockup de teléfono —decenas de piezas de muchos colores en una
/// caja de ~125x265 pt, con sus rótulos dentro— no cumple ninguna de
/// las dos y cada pieza salía como una imagen suelta en el flujo (el
/// PDF nuevo: 1.057 dibujos rasterizados, 1.063 imágenes, 60 páginas
/// en LibreOffice para 14 de PDF; las pantallas, rotas). Este pase
/// agrupa SIN mirar la pintura, pero solo racimos DENSOS:
/// - piezas de cualquier forma (un Rectangulo, una Elipse, una Línea
///   o un Triangulo clasificado también es pieza de un compuesto: el
///   marco de un mockup es un Rectangulo y sus barras de texto falso
///   son Triangulos; si no entraran, el mockup quedaría partido entre
///   la imagen del racimo y sus formas sueltas en línea. Una forma
///   nativa suelta sigue siendo forma de Word: solo se rasteriza la
///   que cae dentro de un racimo denso, y el demo de formas (4 piezas)
///   no forma racimo) ni racimos multicolor ya formados en la fase 2
///   (grupo_multicolor: absorber un logo lo pintaría de un solo
///   color). Un racimo monocromo de la fase 1 sí entra como pieza: es
///   de una sola pintura y el rasterizador lo pinta con ella; sus
///   polilíneas ya son locales de su caja y el desplazamiento las
///   sitúa bien.
/// - piezas de lados <= 400 pt: el marco de un mockup (~125x265 pt)
///   entra; un panel de página completa (595x842 pt) no;
/// - hueco entre cajas <= 20 pt (mismo umbral que la fase 1: dentro
///   de un mockup las piezas se tocan o se solapan; tres teléfonos
///   seguidos, a ~12 pt entre sí, forman un racimo por fila);
/// - 12 o más piezas: un mockup trae de 16 a 27 por teléfono;
/// - caja unión de lados <= 500 pt: tres teléfonos seguidos miden
///   ~400x265 pt; una página entera encadenada no cabe;
/// - cobertura >= 0,5: la suma de las áreas de las cajas de las
///   piezas cubre al menos la mitad de la caja unión. Un mockup es
///   una zona casi opaca (medido 0,89-1,33: las cajas se solapan y la
///   suma supera el área unión); un diagrama disperso no llega a 0,3
///   (medido 0,03-0,30 en el PDF nuevo) y no se agrupa. Sin esta
///   guarda, el pase encadenaría figuras sueltas de una página.
/// Sin guarda de texto dentro (a diferencia de la fase 2): los
/// rótulos del mockup son fragmentos de texto y siguen emitiéndose
/// como texto; la imagen solo contiene las piezas vectoriales, con
/// fondo transparente donde no pintan. El racimo sale como UN
/// DibujoVectorial forma=None con sus miembros en `grupo_multicolor`:
/// el rasterizador pinta cada uno con su propio color y grosor.
/// Devuelve (dibujos efectivos, nº de dibujos agrupados, nº de
/// racimos), como los demás pases.
fn agrupar_compuestos_multicolor(
    dibujos: &[DibujoVectorial],
    config: &Config,
) -> (Vec<DibujoVectorial>, usize, usize) {
    const MIN_PIEZAS_COMPUESTO: usize = 12;
    const MAX_LADO_PIEZA_PT: f32 = 400.0;
    // (v0.54, REGLA 1c) El tope de región sube de 500 a 560 pt:
    // una fila de CUATRO teléfonos mide ~525 pt de ancho (la p. 5
    // del PDF de Chromium: 100 piezas, 525,1x270,2 pt, cobertura
    // 2,19) y con 500 se descartaba entera (0 racimos en esa
    // página, los teléfonos despedazados en 3 páginas de Word). La
    // guarda contra el encadenado de figuras dispersas sigue siendo
    // la cobertura >= 0,5, no este tope.
    const MAX_LADO_REGION_PT: f32 = 560.0;
    const COBERTURA_MIN: f32 = 0.5;
    // Un trazo de más de 20 pt no es pieza de un mockup (sus trazos
    // son de ~1 pt): es un ancho de línea en unidades de usuario sin
    // escalar (una diapositiva de 960×540 pt lo trae a 12700). Si se
    // absorbiera en el compuesto, el rasterizador recorrería el
    // lienzo entero por segmento (el disco de unión tiene ese radio)
    // y la conversión pasaría de ~28 s a ~44 s de CPU (kateking,
    // corpus KillerPDF, medido dos veces con ambos binarios). Esas
    // piezas quedan como las dejaba v0.51 (formas nativas o imágenes
    // sueltas pequeñas, de lienzo pequeño y coste despreciable).
    const MAX_GROSOR_PIEZA_PT: f32 = 20.0;
    // Candidatos: piezas sueltas de cualquier forma (incluidas las
    // nativas: el marco y las barras de un mockup lo son) que no sean
    // un racimo multicolor ya formado en la fase 2.
    let candidatos: Vec<usize> = dibujos
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            d.grupo_multicolor.is_none()
                && d.ancho_pt <= MAX_LADO_PIEZA_PT
                && d.alto_pt <= MAX_LADO_PIEZA_PT
                && d.grosor_pt <= MAX_GROSOR_PIEZA_PT
        })
        .map(|(i, _)| i)
        .collect();
    let n = candidatos.len();
    if n < MIN_PIEZAS_COMPUESTO {
        return (dibujos.to_vec(), 0, 0);
    }
    // Union-find por barrido en x (misma estructura que los pases
    // anteriores, pero sin clave de pintura: el compuesto es
    // multicolor por definición).
    let mut padre: Vec<usize> = (0..n).collect();
    fn raiz(padre: &mut Vec<usize>, mut i: usize) -> usize {
        while padre[i] != i {
            padre[i] = padre[padre[i]];
            i = padre[i];
        }
        i
    }
    let mut orden: Vec<usize> = (0..n).collect();
    orden.sort_by(|&a, &b| {
        dibujos[candidatos[a]]
            .x
            .partial_cmp(&dibujos[candidatos[b]].x)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let hueco = |a: &DibujoVectorial, b: &DibujoVectorial| -> (f32, f32) {
        let gx = (a.x.max(b.x) - (a.x + a.ancho_pt).min(b.x + b.ancho_pt)).max(0.0);
        let gy = (a.y.max(b.y) - (a.y + a.alto_pt).min(b.y + b.alto_pt)).max(0.0);
        (gx, gy)
    };
    for ii in 0..n {
        let i = orden[ii];
        let di = &dibujos[candidatos[i]];
        let fin_x = di.x + di.ancho_pt + config.dibujos_umbral_pt;
        for jj in ii + 1..n {
            let j = orden[jj];
            let dj = &dibujos[candidatos[j]];
            if dj.x > fin_x {
                break;
            }
            let (gx, gy) = hueco(di, dj);
            if gx <= config.dibujos_umbral_pt && gy <= config.dibujos_umbral_pt {
                let (ri, rj) = (raiz(&mut padre, i), raiz(&mut padre, j));
                if ri != rj {
                    padre[rj] = ri;
                }
            }
        }
    }
    // Racimos por raíz, en orden de dibujo mínimo (para no alterar
    // el orden de apilado de la página).
    let mut grupos: std::collections::HashMap<usize, Vec<usize>> =
        std::collections::HashMap::new();
    for i in 0..n {
        let r = raiz(&mut padre, i);
        grupos.entry(r).or_default().push(candidatos[i]);
    }
    let mut grupos_ord: Vec<Vec<usize>> = grupos.into_values().collect();
    grupos_ord.sort_by_key(|g| g.iter().map(|&i| dibujos[i].orden).min().unwrap_or(0));
    // Salida ordenada por orden mínimo (como los pases anteriores):
    // cada racimo válido es un dibujo; lo demás pasa tal cual.
    let mut salida_ord: Vec<(u32, DibujoVectorial)> = Vec::new();
    let mut en_racimo = vec![false; dibujos.len()];
    let mut agrupados = 0usize;
    let mut racimos = 0usize;
    // (v0.54, REGLA 1c) Un grupo que supera la región se PARTE por
    // su hueco mayor en el eje que se pasa, en vez de descartarse
    // entero: al rescatar los marcos de los teléfonos (REGLA 1a/1b),
    // dos filas encadenadas forman un grupo de 636 pt de alto y el
    // descarte dejaba las pp. 7–11 del PDF de Chromium con 0
    // racimos (251 piezas sueltas en la p. 8). El hueco mayor es la
    // frontera entre filas (5,6 pt entre marcos): cada parte se
    // vuelve a validar (piezas, tamaño, cobertura) por separado.
    let mut pendientes: Vec<Vec<usize>> = grupos_ord;
    while let Some(g) = pendientes.pop() {
        if g.len() < MIN_PIEZAS_COMPUESTO {
            continue;
        }
        let x0 = g.iter().map(|&i| dibujos[i].x).fold(f32::INFINITY, f32::min);
        let y0 = g.iter().map(|&i| dibujos[i].y).fold(f32::INFINITY, f32::min);
        let x1 = g
            .iter()
            .map(|&i| dibujos[i].x + dibujos[i].ancho_pt)
            .fold(f32::NEG_INFINITY, f32::max);
        let y1 = g
            .iter()
            .map(|&i| dibujos[i].y + dibujos[i].alto_pt)
            .fold(f32::NEG_INFINITY, f32::max);
        if x1 - x0 > MAX_LADO_REGION_PT || y1 - y0 > MAX_LADO_REGION_PT {
            let en_x = x1 - x0 > MAX_LADO_REGION_PT;
            let eje_x = if en_x && y1 - y0 > MAX_LADO_REGION_PT {
                (x1 - x0) / MAX_LADO_REGION_PT > (y1 - y0) / MAX_LADO_REGION_PT
            } else {
                en_x
            };
            let mut ord: Vec<usize> = g.clone();
            if eje_x {
                ord.sort_by(|&a, &b| {
                    dibujos[a]
                        .x
                        .partial_cmp(&dibujos[b].x)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            } else {
                ord.sort_by(|&a, &b| {
                    dibujos[a]
                        .y
                        .partial_cmp(&dibujos[b].y)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            }
            let (ini, fin): (fn(&DibujoVectorial) -> f32, fn(&DibujoVectorial) -> f32) =
                if eje_x {
                    (|d| d.x, |d| d.x + d.ancho_pt)
                } else {
                    (|d| d.y, |d| d.y + d.alto_pt)
                };
            let mut mejor: Option<(usize, f32)> = None;
            let mut veces_max = 0usize;
            let mut hasta = fin(&dibujos[ord[0]]);
            for k in 1..ord.len() {
                let hueco = ini(&dibujos[ord[k]]) - hasta;
                match mejor {
                    // El hueco mayor debe ser ÚNICO: es la frontera
                    // entre dos dibujos (las filas de teléfonos). En
                    // una fila uniforme todos los huecos son iguales
                    // (10 pt) y no hay por donde partir: partir por
                    // el primero recortaría una pieza y agruparía el
                    // resto (590 pt -> 560 pt), que es justo lo que
                    // el tope de región prohíbe.
                    Some((_, h)) if hueco == h => veces_max += 1,
                    Some((_, h)) if hueco > h => {
                        mejor = Some((k, hueco));
                        veces_max = 1;
                    }
                    None if hueco > 0.0 => {
                        mejor = Some((k, hueco));
                        veces_max = 1;
                    }
                    _ => {}
                }
                hasta = hasta.max(fin(&dibujos[ord[k]]));
            }
            match mejor {
                Some((k, h)) if h > 0.0 && veces_max == 1 => {
                    let b = ord.split_off(k);
                    pendientes.push(ord);
                    pendientes.push(b);
                }
                // Sin hueco por donde partir (piezas solapadas en
                // ese eje): se descarta como antes.
                _ => continue,
            }
            continue;
        }
        // Cobertura: un compuesto es una zona casi opaca; un
        // diagrama disperso, no. Las cajas se solapan (marco,
        // pantalla, botones), así que la suma puede superar el área
        // unión: eso también es densidad.
        let area_union = (x1 - x0) * (y1 - y0);
        let area_piezas: f32 = g
            .iter()
            .map(|&i| dibujos[i].ancho_pt * dibujos[i].alto_pt)
            .sum();
        if area_union <= 0.0 || area_piezas / area_union < COBERTURA_MIN {
            continue;
        }
        let primero = &dibujos[g[0]];
        let mut polilineas: Vec<Vec<(f32, f32)>> = Vec::new();
        for &i in &g {
            let d = &dibujos[i];
            for poli in &d.polilineas {
                polilineas.push(
                    poli.iter()
                        .map(|(x, y)| (d.x + x - x0, d.y + y - y0))
                        .collect(),
                );
            }
        }
        let orden_min = g.iter().map(|&i| dibujos[i].orden).min().unwrap_or(0);
        for &i in &g {
            en_racimo[i] = true;
        }
        salida_ord.push((
            orden_min,
            DibujoVectorial {
                x: x0,
                y: y0,
                ancho_pt: x1 - x0,
                alto_pt: y1 - y0,
                color_trazo: primero.color_trazo,
                grosor_pt: primero.grosor_pt,
                con_trazo: primero.con_trazo,
                color_relleno: primero.color_relleno,
                con_relleno: primero.con_relleno,
                forma: None,
                polilineas,
                orden: orden_min,
                rect_original: None,
                grupo_multicolor: Some(g.iter().map(|&i| dibujos[i].clone()).collect()),
                de_racimo: false,
            punteado: None,
            },
        ));
        agrupados += g.len();
        racimos += 1;
    }
    for (i, d) in dibujos.iter().enumerate() {
        if !en_racimo[i] {
            salida_ord.push((d.orden, d.clone()));
        }
    }
    salida_ord.sort_by_key(|(o, _)| *o);
    (
        salida_ord.into_iter().map(|(_, d)| d).collect(),
        agrupados,
        racimos,
    )
}

/// Quita de un camino cerrado los vértices que caen sobre el segmento
/// entre sus dos vecinos (v0.51, W1): un rectángulo o triángulo cuyo
/// camino empieza en mitad de un lado — como exportan LibreOffice y
/// Word, que arrancan el camino en el punto medio del lado inferior —
/// trae una esquina de más sobre la arista y sin esto no se reconoce
/// como rectángulo ni como triángulo (salía como imagen rasterizada).
/// La distancia es a la recta prev-next con la proyección entre ambos
/// (un vértice sobre la prolongación no cuenta). Nunca baja de 3
/// puntos: un triángulo con sus tres esquinas no se toca.
fn quitar_puntos_colineales(pts: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut v = pts.to_vec();
    while v.len() > 3 {
        let n = v.len();
        let mut quitado = false;
        for i in 0..n {
            let prev = v[(i + n - 1) % n];
            let p = v[i];
            let next = v[(i + 1) % n];
            let dx = next.0 - prev.0;
            let dy = next.1 - prev.1;
            let len2 = dx * dx + dy * dy;
            if len2 < 0.01 {
                continue;
            }
            let t = ((p.0 - prev.0) * dx + (p.1 - prev.1) * dy) / len2;
            if !(0.0..=1.0).contains(&t) {
                continue;
            }
            let dist = ((p.0 - prev.0) * dy - (p.1 - prev.1) * dx).abs() / len2.sqrt();
            if dist <= 0.05 {
                v.remove(i);
                quitado = true;
                break;
            }
        }
        if !quitado {
            break;
        }
    }
    v
}

/// (v0.66, R44) Tope de puntos de una forma libre custGeom: por
/// encima, el trazado es un racimo denso (mapa/paper) y rasterizar
/// protege el documento de miles de nodos; por debajo, la forma
/// nativa conserva las coordenadas exactas y es editable.
pub(crate) const MAX_PUNTOS_FORMA_LIBRE: usize = 4000;
pub(crate) const MAX_SUBCAMINOS_FORMA_LIBRE: usize = 1024;

/// ¿Caben estas polilíneas en un custGeom de Word sin deformar?
fn cabe_en_forma_libre(polilineas: &[Vec<(f32, f32)>]) -> bool {
    if polilineas.is_empty() || polilineas.len() > MAX_SUBCAMINOS_FORMA_LIBRE {
        return false;
    }
    let mut total = 0usize;
    let mut utiles = 0usize;
    for p in polilineas {
        total += p.len();
        if total > MAX_PUNTOS_FORMA_LIBRE {
            return false;
        }
        if p.len() >= 2 && p.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
            utiles += 1;
        }
    }
    utiles > 0
}

pub(crate) fn clasificar_forma(polilineas: &[Vec<(f32, f32)>]) -> Option<FormaNativa> {
    if let Some(simple) = clasificar_forma_simple(polilineas) {
        return Some(simple);
    }
    // (v0.66, R44) Lo que no es figura simple ya no va a imagen por
    // defecto: polilíneas, curvas aplanadas y conectores se emiten
    // como forma libre con sus coordenadas. Solo el trazado que no
    // cabe (racimo denso) sigue rasterizado.
    if cabe_en_forma_libre(polilineas) {
        Some(FormaNativa::Libre)
    } else {
        None
    }
}

fn clasificar_forma_simple(polilineas: &[Vec<(f32, f32)>]) -> Option<FormaNativa> {
    if polilineas.len() != 1 {
        return None;
    }
    let p = &polilineas[0];
    if p.len() < 2 {
        return None;
    }
    let cerrado = dist_puntos(p[0], p[p.len() - 1]) <= 0.05;
    if !cerrado {
        if puntos_colineales(p, 0.5) {
            return Some(FormaNativa::Linea);
        }
        return None;
    }
    // Cerrado: quitar el punto repetido del final y los duplicados.
    let mut pts: Vec<(f32, f32)> = p[..p.len() - 1].to_vec();
    pts.dedup_by(|a, b| dist_puntos(*a, *b) <= 0.01);
    // (v0.51, W1) Vértices sobre una arista (camino que empieza en
    // mitad de un lado): no son esquinas; se ignoran al contar, pero
    // solo si el resultado es un triángulo o un rectángulo. Un camino
    // con muchos puntos (una elipse aplanada) no se toca: quitarle
    // sus puntos casi colineales de la curva podría bajarlo de 16 y
    // dejar de reconocerlo como elipse.
    let pts_colineales = quitar_puntos_colineales(&pts);
    let pts = if pts_colineales.len() == 3 || pts_colineales.len() == 4 {
        pts_colineales
    } else {
        pts
    };
    match pts.len() {
        3 => {
            let area = ((pts[1].0 - pts[0].0) * (pts[2].1 - pts[0].1)
                - (pts[2].0 - pts[0].0) * (pts[1].1 - pts[0].1))
                .abs()
                / 2.0;
            if area > 1.0 {
                Some(FormaNativa::Triangulo)
            } else {
                None
            }
        }
        4 => {
            if es_rectangulo(&pts) {
                Some(FormaNativa::Rectangulo)
            } else {
                None
            }
        }
        _ => {
            if pts.len() >= 16 && (encaja_elipse(&pts) || geometria_elipse(&pts).is_some()) {
                Some(FormaNativa::Elipse)
            } else if es_rectangulo_redondeado(&pts) {
                Some(FormaNativa::Rectangulo)
            } else {
                None
            }
        }
    }
}

/// Puntos de una polilínea sin los duplicados consecutivos (un
/// segmento de longitud cero, como el `l` final de un camino que ya
/// está en su punto de cierre, deja el mismo punto dos veces).
fn puntos_sin_duplicados(p: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = Vec::with_capacity(p.len());
    for &q in p {
        if let Some(&u) = out.last() {
            if dist_puntos(u, q) <= 0.01 {
                continue;
            }
        }
        out.push(q);
    }
    out
}

/// ¿Dos dibujos trazan la misma geometría? Misma caja (0.5 pt) y las
/// mismas polilíneas punto a punto (0.5 pt): el relleno y el trazo de
/// una forma se pintan sobre el mismo camino, con los mismos números.
/// Los duplicados consecutivos no cuentan: un camino puede traer un
/// segmento de longitud cero al cerrar (`l` al punto final) que el
/// otro no trae.
fn misma_geometria(a: &DibujoVectorial, b: &DibujoVectorial) -> bool {
    (a.x - b.x).abs() <= 0.5
        && (a.y - b.y).abs() <= 0.5
        && (a.ancho_pt - b.ancho_pt).abs() <= 0.5
        && (a.alto_pt - b.alto_pt).abs() <= 0.5
        && a.polilineas.len() == b.polilineas.len()
        && a.polilineas.iter().zip(b.polilineas.iter()).all(|(pa, pb)| {
            let pa = puntos_sin_duplicados(pa);
            let pb = puntos_sin_duplicados(pb);
            pa.len() == pb.len()
                && pa
                    .iter()
                    .zip(pb.iter())
                    .all(|(u, v)| (u.0 - v.0).abs() <= 0.5 && (u.1 - v.1).abs() <= 0.5)
        })
}

/// ¿Dos dibujos se complementan en pintura? Uno solo relleno y el
/// otro solo trazo: juntos son una forma con relleno y trazo. Un
/// dibujo que ya trae ambas cosas no complementa a otro.
fn pintura_complementaria(a: &DibujoVectorial, b: &DibujoVectorial) -> bool {
    (a.con_relleno && !a.con_trazo && b.con_trazo && !b.con_relleno)
        || (b.con_relleno && !b.con_trazo && a.con_trazo && !a.con_relleno)
}

/// Fusiona la pintura partida de una misma forma (v0.51, W1): hay
/// exportadores (LibreOffice, Word) que pintan una forma en dos
/// operaciones sobre el MISMO camino — primero el relleno (`f`) y
/// luego el trazo (`S`) — y cada operación llega como un dibujo
/// suelto: la forma salía duplicada (dos elipses, una con relleno y
/// otra hueca) o partida en dos imágenes (relleno y borde por
/// separado). Dos dibujos con la misma geometría y pintura
/// complementaria son UNA sola forma con relleno y trazo. No se
/// fusiona nada más: dos formas distintas que comparten caja pero no
/// camino (un rectángulo relleno con otro hueco encima) siguen siendo
/// dos dibujos. Se corre antes del filtro de consumo, para que el
/// filtro decida una sola vez, con la pintura completa.
pub(crate) fn fusionar_pintura_duplicada(dibujos: &mut Vec<DibujoVectorial>) {
    // Por caja cuantizada (0.5 pt): solo dos dibujos con la misma
    // caja pueden ser la misma forma pintada dos veces; así el pase
    // es lineal y no cuadrático en páginas densas.
    let mut cajas: std::collections::HashMap<(i32, i32, i32, i32), Vec<usize>> =
        std::collections::HashMap::new();
    for (idx, d) in dibujos.iter().enumerate() {
        let clave = (
            (d.x * 2.0).round() as i32,
            (d.y * 2.0).round() as i32,
            (d.ancho_pt * 2.0).round() as i32,
            (d.alto_pt * 2.0).round() as i32,
        );
        cajas.entry(clave).or_default().push(idx);
    }
    let mut absorbidos: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for indices in cajas.values() {
        for (pos, &a) in indices.iter().enumerate() {
            if absorbidos.contains(&a) {
                continue;
            }
            for &b in &indices[pos + 1..] {
                if absorbidos.contains(&b) {
                    continue;
                }
                if misma_geometria(&dibujos[a], &dibujos[b])
                    && pintura_complementaria(&dibujos[a], &dibujos[b])
                {
                    let (con_trazo, color_trazo, grosor_pt, con_relleno, color_relleno, orden) = {
                        let o = &dibujos[b];
                        (
                            o.con_trazo,
                            o.color_trazo,
                            o.grosor_pt,
                            o.con_relleno,
                            o.color_relleno,
                            o.orden,
                        )
                    };
                    let d = &mut dibujos[a];
                    if con_trazo {
                        d.con_trazo = true;
                        d.color_trazo = color_trazo;
                        d.grosor_pt = grosor_pt;
                    }
                    if con_relleno {
                        d.con_relleno = true;
                        d.color_relleno = color_relleno;
                    }
                    d.orden = d.orden.min(orden);
                    absorbidos.insert(b);
                    break;
                }
            }
        }
    }
    if !absorbidos.is_empty() {
        let mut i = 0;
        dibujos.retain(|_| {
            let k = i;
            i += 1;
            !absorbidos.contains(&k)
        });
    }
}

/// True si hay un borde horizontal de tabla a la altura `y` a la
/// altura de `xc`: la regla cruza xc, o uno de sus extremos queda a
/// menos de 40 pt de xc. Lo segundo cubre la columna extrema de
/// una tabla (p. ej. la columna "#" del simposio, cuyo borde
/// izquierdo está en x=72 mientras la fila empieza en x=96.6): el
/// borde vertical de esa columna termina exactamente a la altura
/// del borde superior/inferior de la tabla, aunque la regla no lo
/// cruce.
pub(crate) fn borde_horizontal_en(y: f32, xc: f32, reglas_h: &[ReglaHorizontal]) -> bool {
    reglas_h.iter().any(|h| {
        (h.y - y).abs() <= 2.0
            && (h.x0 <= xc + 1.0 && h.x1 >= xc - 1.0
                || (h.x0 - xc).abs() <= 40.0
                || (h.x1 - xc).abs() <= 40.0)
    })
}

/// Cadena vertical (v0.10): un borde de tabla se dibuja en trozos
/// (Word exporta cada borde de celda por separado; los bordes dobles
/// dejan tics de ~4 pt entre segmentos). Desde el dibujo se sube y
/// se baja por segmentos verticales finos en la misma x (otros
/// dibujos o reglas) que se tocan; si los dos extremos de la cadena
/// tocan reglas horizontales, el dibujo es un fragmento de ese borde
/// y no una figura suelta. Una línea vertical suelta (la "||" de una
/// diapositiva) no se extiende ni toca reglas en sus extremos, así
/// que se conserva.
pub(crate) fn cadena_vertical_es_borde(
    d: &DibujoVectorial,
    dibujos: &[DibujoVectorial],
    reglas_h: &[ReglaHorizontal],
    reglas_v: &[ReglaVertical],
) -> bool {
    let xc = d.x + d.ancho_pt / 2.0;
    let mut y0 = d.y;
    let mut y1 = d.y + d.alto_pt;
    let mut segmentos: Vec<(f32, f32)> = Vec::new();
    for v in reglas_v {
        if (v.x - xc).abs() <= 2.0 {
            segmentos.push((v.y0, v.y1));
        }
    }
    for o in dibujos {
        if o.ancho_pt <= 3.5 && (o.x + o.ancho_pt / 2.0 - xc).abs() <= 2.0 {
            segmentos.push((o.y, o.y + o.alto_pt));
        }
    }
    loop {
        let mut cambio = false;
        for (s0, s1) in &segmentos {
            if *s1 >= y0 - 1.0
                && *s0 <= y1 + 1.0
                && (*s0 < y0 - 0.01 || *s1 > y1 + 0.01)
            {
                y0 = y0.min(*s0);
                y1 = y1.max(*s1);
                cambio = true;
            }
        }
        if !cambio {
            break;
        }
    }
    // Si la cadena no se extendió más allá del propio dibujo, es una
    // línea suelta: lo decide el test de extremos, no la cadena.
    if y1 - y0 <= d.alto_pt + 0.01 {
        return false;
    }
    borde_horizontal_en(y0, xc, reglas_h) && borde_horizontal_en(y1, xc, reglas_h)
}

/// Consumo real (v0.10): true si el dibujo ya quedó como otra cosa y
/// por tanto no debe duplicarse como forma ni como imagen. La caja
/// del dibujo está en coordenadas desde arriba (x, y, ancho_pt,
/// alto_pt); las reglas y los rellenos también.
/// Luminancia relativa WCAG y contraste entre dos colores RGB
/// (v0.43, punto 6d): distingue el texto que se lee SOBRE un
/// rectángulo (contraste alto: texto claro sobre banda oscura o al
/// revés) de la tinta del propio texto (contraste ~1: subrayado o
/// tachado del mismo color que el texto).
fn luminancia_relativa((r, g, b): (u8, u8, u8)) -> f32 {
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

fn contraste_luminancia(a: (u8, u8, u8), b: (u8, u8, u8)) -> f32 {
    let (l1, l2) = (luminancia_relativa(a), luminancia_relativa(b));
    let (mayor, menor) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (mayor + 0.05) / (menor + 0.05)
}

/// (v0.54, REGLA 1) ¿Es este rectángulo una capa de un dibujo
/// compuesto denso, y no una celda de tabla? Regla en una frase:
/// «un rectángulo que contiene tres o más dibujos dentro de su caja
/// es una capa de un dibujo compuesto (el cuerpo de un teléfono
/// contiene a su pantalla, sus barras y sus iconos; la pantalla
/// contiene sus barras), no el fondo ni el borde de una celda».
/// Las capas de un compuesto se contienen unas a otras (el cuerpo
/// contiene a la pantalla y la pantalla a sus barras), mientras que
/// el sombreado de un párrafo dentro de una celda solo contiene
/// texto —los fragmentos no son dibujos— y el borde de una celda no
/// contiene nada. Con menos de tres piezas dentro, el rectángulo
/// sigue siendo candidato a celda: una celda con un icono suelto no
/// se rescata. La identidad es el `orden` (único por página antes
/// del agrupamiento): el propio dibujo no se cuenta.
fn capa_de_compuesto(d: &DibujoVectorial, dibujos: &[DibujoVectorial]) -> bool {
    let x0 = d.x;
    let y0 = d.y;
    let x1 = d.x + d.ancho_pt;
    let y1 = d.y + d.alto_pt;
    let mut dentro = 0usize;
    for otro in dibujos {
        if otro.orden == d.orden {
            continue;
        }
        if otro.x >= x0 - 1.5
            && otro.y >= y0 - 1.5
            && otro.x + otro.ancho_pt <= x1 + 1.5
            && otro.y + otro.alto_pt <= y1 + 1.5
        {
            dentro += 1;
            if dentro >= 3 {
                return true;
            }
        }
    }
    false
}

pub(crate) fn dibujo_consumido(
    d: &DibujoVectorial,
    reglas_h: &[ReglaHorizontal],
    reglas_v: &[ReglaVertical],
    rellenos: &[Relleno],
    degradados: &[Degradado],
    fragmentos: &[Fragmento],
    dibujos: &[DibujoVectorial],
    imagenes: &[ImagenExtraida],
    ancho_pag: f32,
    alto_pag: f32,
) -> bool {
    let x0 = d.x;
    let y0 = d.y;
    let x1 = d.x + d.ancho_pt;
    let y1 = d.y + d.alto_pt;
    // Fondo de página completa.
    if d.ancho_pt >= 0.8 * ancho_pag && d.alto_pt >= 0.8 * alto_pag {
        return true;
    }
    // (v0.35) Banda de página o columna lateral: un rectángulo de
    // color que cubre todo el ancho en la parte superior, o una
    // columna alta y angosta, sin texto encima y sin estar tapado
    // entero por una imagen, es un elemento de diseño (la banda azul
    // de un capítulo, la columna lateral de una figura), no el fondo
    // de una celda de tabla: nunca se consume. Sin esto, la banda de
    // las págs. 74/85 del Cosmos (un `re` que también se registra
    // como Relleno) desaparecía del Word — lo detectó la verificación
    // visual. El fondo de una fila de cabecera de tabla lleva texto
    // encima, así que la condición de no-texto lo deja fuera; y un
    // rectángulo tapado entero por una imagen (la columna lateral de
    // la pág. 209, detrás de su foto a página completa) tampoco se
    // rescata: no se ve.
    if matches!(d.forma, Some(FormaNativa::Rectangulo)) {
        if let Some((r, g, b)) = d.color_relleno {
            if (r, g, b) != (255, 255, 255) {
                let es_banda = d.x <= 2.0
                    && d.x + d.ancho_pt >= ancho_pag - 2.0
                    && d.y <= 10.0
                    && d.alto_pt >= 40.0;
                let es_columna =
                    d.ancho_pt <= 0.6 * ancho_pag && d.alto_pt >= 150.0;
                if es_banda || es_columna {
                    let texto_encima = fragmentos.iter().any(|f| {
                        let fx0 = f.x;
                        let fx1 = f.x + f.ancho;
                        let fy0 = f.y - f.tamano;
                        let fy1 = f.y;
                        fx0 < x1 && fx1 > x0 && fy0 < y1 && fy1 > y0
                    });
                    let tapado_por_imagen = imagenes.iter().any(|img| {
                        img.x <= x0 + 2.0
                            && img.y <= y0 + 2.0
                            && img.x + img.ancho_pt >= x1 - 2.0
                            && img.y + img.alto_pt >= y1 - 2.0
                    });
                    if !texto_encima && !tapado_por_imagen {
                        return false;
                    }
                }
            }
        }
    }
    // Relleno o degradado con la misma caja. Pero NO para un
    // rectángulo: un `re` con relleno registra SIEMPRE un Relleno con
    // su misma caja, y un rectángulo con relleno es también una forma
    // (la tarjeta de una diapositiva). Para el rectángulo decide el
    // test de arista compartida de abajo: si sus bordes los comparte
    // con celdas vecinas, es el fondo de una celda de tabla; si no,
    // es una forma suelta.
    let misma_caja = |a0: f32, b0: f32, a1: f32, b1: f32| {
        (a0 - x0).abs() <= 1.5
            && (b0 - y0).abs() <= 1.5
            && (a1 - x1).abs() <= 1.5
            && (b1 - y1).abs() <= 1.5
    };
    let es_rectangulo = matches!(d.forma, Some(FormaNativa::Rectangulo));
    // (v0.77, R84) Una punteada de rectángulos pequeños (divisoria
    // o borde punteado de recuadro) comparte caja con el relleno
    // del panel que bordea, pero no es ese relleno: es el borde.
    // Consumirla dejaba el recuadro rosa sin borde. El escritor
    // la emite como punteado verdadero.
    if d.polilineas.len() >= 8
        && d.polilineas.iter().all(|p| {
            if p.len() < 4 || p.len() > 6 {
                return false;
            }
            let (mut x0, mut y0, mut x1, mut y1) =
                (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for q in p {
                x0 = x0.min(q.0);
                y0 = y0.min(q.1);
                x1 = x1.max(q.0);
                y1 = y1.max(q.1);
            }
            let (w, h) = (x1 - x0, y1 - y0);
            w > 0.0 && h > 0.0 && w <= 14.0 && h <= 14.0 && (w <= 4.5 || h <= 4.5)
        })
    {
        return false;
    }
    if !es_rectangulo {
        if rellenos
            .iter()
            .any(|r| misma_caja(r.x0, r.y0, r.x1, r.y1))
        {
            return true;
        }
        if degradados
            .iter()
            .any(|g| misma_caja(g.x0, g.y0, g.x1, g.y1))
        {
            return true;
        }
    }
    // Rectángulo contenido en un relleno del MISMO color y
    // ESTRICTAMENTE mayor que él: es una capa del relleno de una
    // celda (p. ej. el sombreado del párrafo dentro de la celda de
    // cabecera, inset respecto al borde), no una forma suelta. Lo de
    // "estrictamente mayor" es esencial: un `re` con relleno
    // registra su PROPIO Relleno con su misma caja y color, y sin
    // esa condición todo rectángulo con relleno se comería a sí
    // mismo. El color igual es lo que lo distingue de una forma
    // puesta encima de una banda de fondo (que es de otro color y
    // se conserva).
    if es_rectangulo {
        if let Some((r, g, b)) = d.color_relleno {
            // (v0.54, REGLA 1a) Pero no si es capa de un compuesto:
            // el cuerpo de un teléfono está contenido en el relleno
            // de su marco exterior, del mismo color, y no por eso es
            // el sombreado de una celda — contiene a su pantalla y
            // sus piezas (ver capa_de_compuesto).
            if rellenos.iter().any(|rel| {
                rel.color == (r, g, b)
                    && rel.x0 <= x0 + 1.5
                    && rel.y0 <= y0 + 1.5
                    && rel.x1 >= x1 - 1.5
                    && rel.y1 >= y1 - 1.5
                    && (rel.x1 - rel.x0 > x1 - x0 + 1.0
                        || rel.y1 - rel.y0 > y1 - y0 + 1.0)
            }) && !capa_de_compuesto(d, dibujos)
            {
                return true;
            }
        }
    }
    let xc = (x0 + x1) / 2.0;
    let yc = (y0 + y1) / 2.0;
    let vertical_en = |x: f32, y: f32| {
        reglas_v
            .iter()
            .any(|v| (v.x - x).abs() <= 2.0 && v.y0 <= y + 1.0 && v.y1 >= y - 1.0)
    };
    // Línea fina horizontal (alto <= 3.5 pt): un subrayado o tachado
    // si hay texto encima, o el borde de una fila de tabla si sus
    // extremos se cruzan con dos reglas verticales, o el borde
    // superior/inferior de una tabla si abarca una fila entera (la
    // fila de título no tiene bordes verticales, así que sus
    // extremos no tocan ninguna regla vertical).
    if d.alto_pt <= 3.5 {
        let solapa = |f: &Fragmento| {
            let ox0 = f.x.max(x0);
            let ox1 = (f.x + f.ancho).min(x1);
            ox1 - ox0 >= 0.4 * d.ancho_pt
        };
        // (v0.43, punto 6d) Una banda fina de color con texto DENTRO
        // no es un subrayado ni un tachado: el texto vive sobre la
        // banda (su caja la cruza en vertical) y contrasta con ella
        // (texto claro sobre banda oscura o al revés), así que la
        // banda es el fondo del texto y no se consume. Es la banda
        // negra del código de barras de la contraportada del Cosmos
        // (31×3 pt, texto blanco «ISBN: …» encima): se la comía
        // como subrayado y el código quedaba sin su banda. Un
        // subrayado real tiene el texto entero por encima de la
        // línea; un tachado la cruza pero con el mismo color que el
        // texto (la línea es tinta del texto).
        let es_texto_de_banda = |f: &Fragmento| -> bool {
            let fy0 = f.y - f.tamano;
            let fy1 = f.y;
            if !(fy0 < y0 && fy1 > y0) {
                return false;
            }
            let Some((r, g, b)) = d.color_relleno else {
                return false;
            };
            let color_texto = f.color.unwrap_or((0, 0, 0));
            contraste_luminancia(color_texto, (r, g, b)) >= 4.5
        };
        if fragmentos.iter().any(|f| {
            solapa(f)
                && f.y >= yc - 4.0
                && f.y <= yc + f.tamano * 0.5
                && !es_texto_de_banda(f)
        }) {
            return true;
        }
        if vertical_en(x0, yc) && vertical_en(x1, yc) {
            return true;
        }
        // Abarca una fila: en otra y (a menos de 120 pt) hay ≥2
        // segmentos de regla horizontal cubiertos por la línea (una
        // fila de ≥2 celdas) y esa fila es un borde real (reglas
        // verticales cruzando sus extremos). Una línea divisoria de
        // diapositiva no cubre una fila de tabla, así que no se come.
        for h in reglas_h {
            let dy = (h.y - yc).abs();
            if dy <= 1.0 || dy > 120.0 {
                continue;
            }
            let y2 = h.y;
            let mut segs: Vec<&ReglaHorizontal> = reglas_h
                .iter()
                .filter(|r| {
                    (r.y - y2).abs() <= 2.0 && r.x0 >= x0 - 2.0 && r.x1 <= x1 + 2.0
                })
                .collect();
            if segs.len() < 2 {
                continue;
            }
            segs.sort_by(|a, b| a.x0.partial_cmp(&b.x0).unwrap_or(std::cmp::Ordering::Equal));
            let x_izq = segs.first().unwrap().x0;
            let x_der = segs.last().unwrap().x1;
            // (v0.51, W1) Dos celdas se separan por un borde vertical:
            // si ninguna junta entre tramos consecutivos tiene una
            // regla vertical que cruce esta y, los tramos no son dos
            // celdas sino una sola arista partida en dos (el camino
            // de un rectángulo que empieza en mitad de un lado, como
            // exportan LibreOffice y Word, parte su borde en dos
            // tramos colineales contiguos). Sin divisor no hay fila:
            // una línea suelta cerca de esa arista no es su borde.
            let hay_divisor = segs.windows(2).any(|w| {
                (w[1].x0 - w[0].x1).abs() <= 2.0
                    && reglas_v.iter().any(|v| {
                        (v.x - (w[0].x1 + w[1].x0) / 2.0).abs() <= 2.0
                            && v.y0 <= y2 + 1.0
                            && v.y1 >= y2 - 1.0
                    })
            });
            if !hay_divisor {
                continue;
            }
            let v_cruza = |x: f32| {
                reglas_v.iter().any(|v| {
                    (v.x - x).abs() <= 2.0 && v.y0 <= y2 + 1.0 && v.y1 >= y2 - 1.0
                })
            };
            if v_cruza(x_izq) && v_cruza(x_der) {
                return true;
            }
        }
    }
    // Línea fina vertical (ancho <= 3.5 pt): borde de columna de
    // tabla si sus extremos caen a la altura de bordes horizontales
    // (cruzan su x o quedan cerca, ver borde_horizontal_en), o si
    // forma parte de una cadena vertical (bordes dibujados en
    // trozos) cuyos extremos caen a esa altura.
    if d.ancho_pt <= 3.5 {
        if borde_horizontal_en(y0, xc, reglas_h) && borde_horizontal_en(y1, xc, reglas_h) {
            return true;
        }
        if cadena_vertical_es_borde(d, dibujos, reglas_h, reglas_v) {
            return true;
        }
    }
    // Rectángulo: borde de celda si alguna arista se prolonga más
    // allá de su caja (la celda vecina comparte ese borde). La regla
    // vecina debe además tocar o solapar la caja: una regla en la
    // misma x pero a 300 pt de distancia es otra figura, no la
    // continuación del borde (sin esto, dos rectángulos alineados en
    // vertical se comían el uno al otro).
    // (v0.40) Un rectángulo cuya caja coincide con una imagen
    // (±2 pt, la misma tolerancia del respaldo en bloque_dibujo) es
    // el marco de esa foto, no una celda: nunca se consume por
    // arista prolongada. (Cosmos p. 40: el marco de foto
    // 338.9×205.3 en y 73.7-279.0 y el rectángulo del pie en y
    // 279.9-327.3, misma x, con hueco de solo 0.9 pt, se comían el
    // uno al otro como "borde de celda" y el marco desaparecía del
    // Word; el marco coincide con su foto Im40, el pie no.)
    // NOTA: estrechar el "toque" de 1.0 a 0.25 pt se probó y se
    // descartó: el corpus se movía (CompactedPDFSyntaxMatrix pasaba
    // de 2 a 13 formas y 2404.15506v4 de 1114 a 1151: las celdas de
    // esas matrices comparten aristas con huecos < 1 pt y dejaban de
    // consumirse como bordes de tabla, saliendo como rectángulos
    // grises flotantes). El toque de 1.0 pt se conserva.
    if es_rectangulo {
        let es_marco_foto = imagenes.iter().any(|img| {
            (x0 - img.x).abs() <= 2.0
                && (y0 - img.y).abs() <= 2.0
                && (x1 - (img.x + img.ancho_pt)).abs() <= 2.0
                && (y1 - (img.y + img.alto_pt)).abs() <= 2.0
        });
        if es_marco_foto {
            return false;
        }
        let h_prolongada = |y: f32| {
            reglas_h.iter().any(|h| {
                (h.y - y).abs() <= 2.0
                    && h.x0 <= x1 + 1.0
                    && h.x1 >= x0 - 1.0
                    && (h.x0 <= x0 - 3.0 || h.x1 >= x1 + 3.0)
            })
        };
        let v_prolongada = |x: f32| {
            reglas_v.iter().any(|v| {
                (v.x - x).abs() <= 2.0
                    && v.y0 <= y1 + 1.0
                    && v.y1 >= y0 - 1.0
                    && (v.y0 <= y0 - 3.0 || v.y1 >= y1 + 3.0)
            })
        };
        // (v0.54, REGLA 1b) Pero no si es capa de un compuesto: la
        // pantalla de un teléfono comparte sus aristas verticales
        // con su cuerpo, cuyas reglas se prolongan por el bisel, y
        // no por eso es una celda — contiene sus barras y sus
        // iconos (ver capa_de_compuesto).
        if (h_prolongada(y0) || h_prolongada(y1) || v_prolongada(x0) || v_prolongada(x1))
            && !capa_de_compuesto(d, dibujos)
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod pruebas_logos {
    use super::*;

    /// Dibujo de prueba: un cuadrado de (w, h) en (x, y), con su
    /// polilínea local, pintado con relleno `relleno` y/o trazo.
    fn dibujo(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        trazo: (u8, u8, u8),
        relleno: Option<(u8, u8, u8)>,
        con_trazo: bool,
        forma: Option<FormaNativa>,
        orden: u32,
    ) -> DibujoVectorial {
        DibujoVectorial {
            x,
            y,
            ancho_pt: w,
            alto_pt: h,
            color_trazo: trazo,
            grosor_pt: 0.25,
            con_trazo,
            color_relleno: relleno,
            con_relleno: relleno.is_some(),
            forma,
            polilineas: vec![vec![
                (0.0, 0.0),
                (w, 0.0),
                (w, h),
                (0.0, h),
                (0.0, 0.0),
            ]],
            orden,
            rect_original: None,
            grupo_multicolor: None,
            de_racimo: false,
        punteado: None,
        }
    }

    fn fragmento(x: f32, y: f32, tamano: f32, ancho: f32, texto: &str) -> Fragmento {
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

    /// Corona de juguete (24 piezas en 5 claves, como la del CSIC):
    /// 2 piezas mayores (28x18 y 41x14) y 22 diminutas (3x3) en
    /// 3 colores, todas en una caja de ~100x18 pt.
    fn corona_juguete() -> Vec<DibujoVectorial> {
        let azul = (47, 51, 60);
        let dorado = (187, 149, 10);
        let negro = (0, 0, 0);
        let mut v = vec![
            dibujo(148.6, 247.2, 28.5, 17.9, negro, Some(azul), false, None, 45),
            dibujo(129.7, 253.3, 41.5, 14.1, negro, Some(azul), false, None, 47),
        ];
        let mut orden = 48u32;
        for k in 0..22 {
            let x = 154.0 + (k % 11) as f32 * 2.0;
            let y = 249.0 + (k / 11) as f32 * 8.0;
            let (trazo, relleno, con_trazo) = match k % 3 {
                0 => (negro, Some(azul), false),
                1 => (negro, None, true),
                _ => (negro, Some(dorado), true),
            };
            v.push(dibujo(x, y, 3.0, 3.0, trazo, relleno, con_trazo, None, orden));
            orden += 1;
        }
        v
    }

    #[test]
    fn logo_multicolor_agrupa_en_una_imagen() {
        let mut dibujos = corona_juguete();
        // Dos dibujos ajenos que no deben tocarse: un rectángulo
        // lejos y una pieza diminuta suelta lejos.
        dibujos.push(dibujo(
            300.0,
            300.0,
            50.0,
            50.0,
            (0, 0, 0),
            Some((255, 255, 255)),
            false,
            Some(FormaNativa::Rectangulo),
            200,
        ));
        dibujos.push(dibujo(400.0, 400.0, 3.0, 3.0, (0, 0, 0), Some((47, 51, 60)), false, None, 201));
        let (salida, agrupados, racimos) = agrupar_dibujos_densos(&dibujos, &[], &Config::default());
        assert_eq!(agrupados, 24);
        assert_eq!(racimos, 1);
        assert_eq!(salida.len(), 3);
        let logo = salida
            .iter()
            .find(|d| d.grupo_multicolor.is_some())
            .expect("falta el racimo logo");
        assert_eq!(logo.forma, None);
        assert_eq!(logo.grupo_multicolor.as_ref().unwrap().len(), 24);
        assert!((logo.x - 129.7).abs() < 0.01);
        assert!((logo.y - 247.2).abs() < 0.01);
        assert!((logo.ancho_pt - 47.4).abs() < 0.01);
        assert!((logo.alto_pt - 20.2).abs() < 0.01);
    }

    #[test]
    fn logo_con_texto_dentro_no_agrupa() {
        let dibujos = corona_juguete();
        // «MINISTERIO» fuera (a la derecha) no bloquea; un fragmento
        // con el centro DENTRO de la caja unión sí bloquea la FASE 2
        // (un logo no lleva rótulo dentro).
        let fuera = fragmento(190.0, 258.0, 7.2, 38.0, "MINISTERIO");
        let (salida, agrupados, racimos) = agrupar_dibujos_densos(&dibujos, &[fuera], &Config::default());
        assert_eq!((agrupados, racimos), (24, 1));
        assert_eq!(salida.len(), 1);
        let dentro = fragmento(150.0, 258.0, 7.2, 20.0, "CSIC");
        // La fase 2 sola sigue rechazándolo: el invariante de logo
        // no cambia.
        let (_, agrupados_2, racimos_2) =
            agrupar_logos_multicolor(&dibujos, std::slice::from_ref(&dentro));
        assert_eq!((agrupados_2, racimos_2), (0, 0));
        // (v0.52, W2, fase 3) Pero el pipeline completo SÍ lo agrupa:
        // la corona con su rótulo dentro es un compuesto denso (24
        // piezas, cobertura > 1) y la fase 3 no tiene guarda de texto
        // dentro — el rótulo sigue siendo texto, no forma parte de la
        // imagen — así que el resultado es la misma imagen única que
        // daría la fase 2 sin texto dentro.
        let (salida, agrupados, racimos) =
            agrupar_dibujos_densos(&dibujos, std::slice::from_ref(&dentro), &Config::default());
        assert_eq!((agrupados, racimos), (24, 1));
        assert_eq!(salida.len(), 1);
        assert!(salida.iter().all(|d| d.grupo_multicolor.is_some()));
    }

    #[test]
    fn logo_pocas_piezas_no_agrupa() {
        let dibujos: Vec<DibujoVectorial> = corona_juguete().into_iter().take(11).collect();
        let (salida, agrupados, racimos) = agrupar_dibujos_densos(&dibujos, &[], &Config::default());
        assert_eq!((agrupados, racimos), (0, 0));
        assert_eq!(salida.len(), 11);
    }

    #[test]
    fn logo_region_grande_no_agrupa() {
        // 30 piezas diminutas encadenadas con hueco 5 pt, en 3
        // claves de pintura (para que la fase 1 no las agrupe: como
        // mucho 10 por clave): la unión mide ~240 pt de ancho, más
        // que el tope de región (150).
        let mut dibujos = Vec::new();
        for k in 0..30 {
            let relleno = match k % 3 {
                0 => Some((47, 51, 60)),
                1 => Some((187, 149, 10)),
                _ => None,
            };
            let con_trazo = k % 3 == 2;
            dibujos.push(dibujo(
                10.0 + k as f32 * 8.0,
                100.0,
                3.0,
                3.0,
                (0, 0, 0),
                relleno,
                con_trazo,
                None,
                k as u32,
            ));
        }
        let (salida, agrupados, racimos) = agrupar_dibujos_densos(&dibujos, &[], &Config::default());
        assert_eq!((agrupados, racimos), (0, 0));
        assert_eq!(salida.len(), 30);
    }

    #[test]
    fn logo_rectangulos_quedan_fuera() {
        // 12 rectángulos diminutos juntos: son bordes/marcos, no
        // trazos de logo, y la FASE 2 no los agrupa como logo.
        let mut dibujos = Vec::new();
        for k in 0..12 {
            dibujos.push(dibujo(
                100.0 + (k % 4) as f32 * 4.0,
                100.0 + (k / 4) as f32 * 4.0,
                3.0,
                3.0,
                (0, 0, 0),
                Some((47, 51, 60)),
                false,
                Some(FormaNativa::Rectangulo),
                k as u32,
            ));
        }
        let (_, agrupados_2, racimos_2) = agrupar_logos_multicolor(&dibujos, &[]);
        assert_eq!((agrupados_2, racimos_2), (0, 0));
        // (v0.52, W2, fase 3) El pipeline completo SÍ los agrupa:
        // 12 rectángulos diminutos apiñados (cobertura 0,65) son un
        // compuesto denso — una fila de chips o botones — y como una
        // sola imagen se ven igual que sueltos; lo que la fase 2
        // protege es que no se confundan con un logo, no que nunca se
        // agrupen.
        let (salida, agrupados, racimos) = agrupar_dibujos_densos(&dibujos, &[], &Config::default());
        assert_eq!((agrupados, racimos), (12, 1));
        assert_eq!(salida.len(), 1);
    }

    #[test]
    fn logo_pieza_grande_queda_fuera() {
        // 12 piezas diminutas juntas y una pieza de 60x10 pt en
        // medio: las 12 forman el logo y la grande queda suelta.
        let mut dibujos = Vec::new();
        for k in 0..12 {
            dibujos.push(dibujo(
                100.0 + (k % 4) as f32 * 4.0,
                100.0 + (k / 4) as f32 * 4.0,
                3.0,
                3.0,
                (0, 0, 0),
                Some((47, 51, 60)),
                false,
                None,
                k as u32,
            ));
        }
        dibujos.push(dibujo(104.0, 104.0, 60.0, 10.0, (0, 0, 0), Some((0, 0, 0)), false, None, 100));
        let (salida, agrupados, racimos) = agrupar_dibujos_densos(&dibujos, &[], &Config::default());
        assert_eq!((agrupados, racimos), (12, 1));
        assert_eq!(salida.len(), 2);
        let logo = salida.iter().find(|d| d.grupo_multicolor.is_some()).unwrap();
        assert_eq!(logo.grupo_multicolor.as_ref().unwrap().len(), 12);
    }

    #[test]
    fn banda_negra_con_texto_blanco_no_se_consume_como_subrayado() {
        // (v0.43, punto 6d) La banda negra del código de barras de
        // la contraportada del Cosmos (31×3 pt, texto blanco
        // «ISBN: 978-84-00-08535-3» con la base dentro de la banda)
        // no es un subrayado: el texto vive DENTRO de la banda y
        // contrasta con ella, así que la banda es su fondo. Antes
        // se consumía como línea fina y el código quedaba sin banda.
        let banda = dibujo(
            228.6,
            243.0,
            31.0,
            3.0,
            (0, 0, 0),
            Some((0, 0, 0)),
            false,
            Some(FormaNativa::Rectangulo),
            10,
        );
        let mut isbn = fragmento(230.0, 245.5, 6.0, 28.0, "ISBN: 978-84-00-08535-3");
        isbn.color = Some((255, 255, 255));
        let consumida = dibujo_consumido(
            &banda,
            &[],
            &[],
            &[],
            &[],
            std::slice::from_ref(&isbn),
            std::slice::from_ref(&banda),
            &[],
            294.0,
            288.0,
        );
        assert!(!consumida, "la banda con texto blanco dentro no se consume");
    }

    #[test]
    fn subrayado_real_si_se_consume() {
        // Control del test anterior: una línea fina negra BAJO un
        // texto negro sí es un subrayado y se consume (el texto
        // está entero por encima de la línea, no la cruza).
        let linea = dibujo(
            100.0,
            110.0,
            50.0,
            1.5,
            (0, 0, 0),
            Some((0, 0, 0)),
            false,
            Some(FormaNativa::Rectangulo),
            10,
        );
        let texto = fragmento(100.0, 108.0, 10.0, 50.0, "texto subrayado");
        let consumida = dibujo_consumido(
            &linea,
            &[],
            &[],
            &[],
            &[],
            std::slice::from_ref(&texto),
            std::slice::from_ref(&linea),
            &[],
            612.0,
            792.0,
        );
        assert!(consumida, "el subrayado real se consume");
    }

    #[test]
    fn tachado_mismo_color_si_se_consume() {
        // Control: una línea fina negra que CRUZA un texto negro es
        // un tachado y se consume (mismo color que el texto: la
        // línea es tinta del texto, no su fondo).
        let linea = dibujo(
            100.0,
            104.0,
            50.0,
            1.5,
            (0, 0, 0),
            Some((0, 0, 0)),
            false,
            Some(FormaNativa::Rectangulo),
            10,
        );
        let texto = fragmento(100.0, 108.0, 10.0, 50.0, "texto tachado");
        let consumida = dibujo_consumido(
            &linea,
            &[],
            &[],
            &[],
            &[],
            std::slice::from_ref(&texto),
            std::slice::from_ref(&linea),
            &[],
            612.0,
            792.0,
        );
        assert!(consumida, "el tachado del mismo color se consume");
    }

    /// Mockup de juguete (v0.52, W2, fase 3): un teléfono de 110x250
    /// pt en (100, 100) — cuerpo oscuro, pantalla blanca, 6 barras y
    /// 12 iconos diminutos — en 5 claves de pintura (para que la fase
    /// 1 no lo agrupe: como mucho 4 por clave) y con un rótulo dentro
    /// (para que la fase 2 lo rechace: unión > 150 pt y texto dentro).
    /// La cobertura es ~0,83 (el cuerpo cubre casi toda la unión).
    fn mockup_juguete() -> Vec<DibujoVectorial> {
        let colores = [
            (20, 16, 17),
            (255, 255, 255),
            (237, 224, 228),
            (123, 30, 58),
            (42, 32, 36),
        ];
        let mut v = vec![
            dibujo(100.0, 100.0, 110.0, 250.0, (0, 0, 0), Some(colores[0]), false, None, 1),
            dibujo(105.0, 110.0, 100.0, 200.0, (0, 0, 0), Some(colores[1]), false, None, 2),
        ];
        let mut orden = 3u32;
        for k in 0..6 {
            let c = colores[2 + (k % 3) as usize];
            v.push(dibujo(
                110.0,
                120.0 + k as f32 * 30.0,
                90.0,
                8.0,
                (0, 0, 0),
                Some(c),
                false,
                None,
                orden,
            ));
            orden += 1;
        }
        for k in 0..12 {
            let c = colores[(k % 5) as usize];
            v.push(dibujo(
                110.0 + (k % 4) as f32 * 24.0,
                320.0 + (k / 4) as f32 * 8.0,
                5.0,
                5.0,
                (0, 0, 0),
                Some(c),
                false,
                None,
                orden,
            ));
            orden += 1;
        }
        v
    }

    #[test]
    fn compuesto_mockup_agrupa_en_una_imagen() {
        let mut dibujos = mockup_juguete();
        // Un rectángulo nativo dentro del teléfono (su barra inferior)
        // se absorbe en el racimo: es pieza del mockup, no una forma
        // suelta. Una pieza suelta lejos no se absorbe.
        dibujos.push(dibujo(
            105.0,
            335.0,
            100.0,
            10.0,
            (0, 0, 0),
            Some((255, 255, 255)),
            false,
            Some(FormaNativa::Rectangulo),
            100,
        ));
        dibujos.push(dibujo(400.0, 400.0, 3.0, 3.0, (0, 0, 0), Some((20, 16, 17)), false, None, 101));
        // Un rótulo dentro del teléfono no bloquea la fase 3 (a
        // diferencia de la fase 2): el texto sigue siendo texto.
        let rotulo = fragmento(150.0, 200.0, 10.0, 40.0, "Ensayo");
        let (salida, agrupados, racimos) =
            agrupar_dibujos_densos(&dibujos, &[rotulo], &Config::default());
        assert_eq!((agrupados, racimos), (21, 1));
        assert_eq!(salida.len(), 2);
        let mockup = salida
            .iter()
            .find(|d| d.grupo_multicolor.is_some())
            .expect("falta el racimo mockup");
        assert_eq!(mockup.forma, None);
        assert_eq!(mockup.grupo_multicolor.as_ref().unwrap().len(), 21);
        assert!((mockup.x - 100.0).abs() < 0.01);
        assert!((mockup.y - 100.0).abs() < 0.01);
        assert!((mockup.ancho_pt - 110.0).abs() < 0.01);
        assert!((mockup.alto_pt - 250.0).abs() < 0.01);
        // Cada pieza conserva su pintura: hay 5 rellenos distintos.
        let mut rellenos: Vec<Option<(u8, u8, u8)>> = mockup
            .grupo_multicolor
            .as_ref()
            .unwrap()
            .iter()
            .map(|d| d.color_relleno)
            .collect();
        rellenos.sort();
        rellenos.dedup();
        assert_eq!(rellenos.len(), 5);
        // La barra inferior (Rectangulo nativo) es miembro del
        // racimo, no una forma suelta: sin ella el mockup quedaría
        // partido entre la imagen y la forma en línea.
        assert!(mockup
            .grupo_multicolor
            .as_ref()
            .unwrap()
            .iter()
            .any(|d| d.forma == Some(FormaNativa::Rectangulo)));
        assert!(!salida.iter().any(|d| d.forma == Some(FormaNativa::Rectangulo)));
    }

    #[test]
    fn compuesto_grosor_absurdo_queda_fuera() {
        // Una pieza con grosor 12700 pt (ancho de línea en unidades
        // de usuario sin escalar, diapositiva kateking del corpus)
        // no se absorbe en el compuesto: al rasterizar, el trazador
        // recorrería el lienzo entero por segmento y la conversión se
        // dispararía de ~28 s a ~44 s de CPU. El resto del mockup
        // agrupa igual y la pieza gorda queda suelta como en v0.51.
        let mut dibujos = mockup_juguete();
        dibujos[0].grosor_pt = 12700.0;
        dibujos.push(dibujo(
            105.0,
            335.0,
            100.0,
            10.0,
            (0, 0, 0),
            Some((255, 255, 255)),
            false,
            Some(FormaNativa::Rectangulo),
            100,
        ));
        let (salida, agrupados, racimos) =
            agrupar_dibujos_densos(&dibujos, &[], &Config::default());
        assert_eq!((agrupados, racimos), (20, 1));
        assert_eq!(salida.len(), 2);
        let mockup = salida
            .iter()
            .find(|d| d.grupo_multicolor.is_some())
            .expect("falta el racimo mockup");
        assert_eq!(mockup.grupo_multicolor.as_ref().unwrap().len(), 20);
        let suelta = salida
            .iter()
            .find(|d| d.grupo_multicolor.is_none())
            .expect("falta la pieza de grosor absurdo");
        assert!((suelta.grosor_pt - 12700.0).abs() < 0.01);
    }

    #[test]
    fn compuesto_disperso_no_agrupa() {
        // 16 piezas diminutas en rejilla con hueco 17 pt (encadenan
        // con el umbral 20) pero cobertura 0,036: un diagrama
        // disperso, no un compuesto.
        let mut dibujos = Vec::new();
        for k in 0..16 {
            let c = match k % 4 {
                0 => Some((20, 16, 17)),
                1 => Some((123, 30, 58)),
                2 => Some((42, 32, 36)),
                _ => None,
            };
            dibujos.push(dibujo(
                100.0 + (k % 4) as f32 * 20.0,
                100.0 + (k / 4) as f32 * 20.0,
                3.0,
                3.0,
                (0, 0, 0),
                c,
                k % 4 == 3,
                None,
                k as u32,
            ));
        }
        let (salida, agrupados, racimos) = agrupar_dibujos_densos(&dibujos, &[], &Config::default());
        assert_eq!((agrupados, racimos), (0, 0));
        assert_eq!(salida.len(), 16);
    }

    #[test]
    fn compuesto_pocas_piezas_no_agrupa() {
        // 11 piezas densas en un bloque de 90x60 pt: por debajo del
        // mínimo de 12, ni la fase 2 (que también pide 12) las toca.
        let dibujos: Vec<DibujoVectorial> = mockup_juguete().into_iter().take(11).collect();
        let (salida, agrupados, racimos) = agrupar_dibujos_densos(&dibujos, &[], &Config::default());
        assert_eq!((agrupados, racimos), (0, 0));
        assert_eq!(salida.len(), 11);
    }

    #[test]
    fn compuesto_region_grande_no_agrupa() {
        // 20 piezas de 20x20 pt en fila con hueco 10 pt, en 5 claves
        // (la fase 1 no las agrupa): la unión mide 590 pt de ancho,
        // más que el tope de región (500), aunque la cobertura es
        // alta (0,68).
        let mut dibujos = Vec::new();
        for k in 0..20 {
            let c = match k % 5 {
                0 => Some((20, 16, 17)),
                1 => Some((123, 30, 58)),
                2 => Some((42, 32, 36)),
                3 => Some((237, 224, 228)),
                _ => Some((255, 255, 255)),
            };
            dibujos.push(dibujo(
                10.0 + k as f32 * 30.0,
                100.0,
                20.0,
                20.0,
                (0, 0, 0),
                c,
                false,
                None,
                k as u32,
            ));
        }
        let (salida, agrupados, racimos) = agrupar_dibujos_densos(&dibujos, &[], &Config::default());
        assert_eq!((agrupados, racimos), (0, 0));
        assert_eq!(salida.len(), 20);
    }

    #[test]
    fn compuesto_pieza_grande_queda_fuera() {
        // 12 piezas densas y una pieza de 450x100 pt encima: las 12
        // forman el compuesto y la grande queda suelta.
        let mut dibujos: Vec<DibujoVectorial> = mockup_juguete().into_iter().take(12).collect();
        dibujos.push(dibujo(100.0, 100.0, 450.0, 100.0, (0, 0, 0), Some((20, 16, 17)), false, None, 50));
        let (salida, agrupados, racimos) = agrupar_dibujos_densos(&dibujos, &[], &Config::default());
        assert_eq!((agrupados, racimos), (12, 1));
        assert_eq!(salida.len(), 2);
        assert!(salida.iter().any(|d| d.ancho_pt == 450.0 && d.grupo_multicolor.is_none()));
    }

    #[test]
    fn compuesto_racimo_multicolor_no_se_absorbe() {
        // Un logo ya formado (grupo_multicolor) solapado con 12
        // piezas densas: la fase 3 agrupa las 12 y deja el logo
        // intacto, sin repintarlo de un solo color.
        let mut dibujos: Vec<DibujoVectorial> = mockup_juguete().into_iter().take(12).collect();
        let mut logo = dibujo(105.0, 105.0, 40.0, 20.0, (0, 0, 0), Some((47, 51, 60)), false, None, 60);
        logo.grupo_multicolor = Some(vec![
            dibujo(105.0, 105.0, 20.0, 20.0, (0, 0, 0), Some((47, 51, 60)), false, None, 61),
            dibujo(125.0, 105.0, 20.0, 20.0, (0, 0, 0), Some((187, 149, 10)), false, None, 62),
        ]);
        dibujos.push(logo);
        let (salida, agrupados, racimos) =
            agrupar_compuestos_multicolor(&dibujos, &Config::default());
        assert_eq!((agrupados, racimos), (12, 1));
        assert_eq!(salida.len(), 2);
        let logo = salida
            .iter()
            .find(|d| {
                d.grupo_multicolor
                    .as_ref()
                    .map(|m| m.len() == 2)
                    .unwrap_or(false)
            })
            .expect("falta el logo intacto");
        assert!((logo.x - 105.0).abs() < 0.01 && (logo.ancho_pt - 40.0).abs() < 0.01);
    }

    fn regla_h(y: f32, x0: f32, x1: f32) -> ReglaHorizontal {
        ReglaHorizontal { y, x0, x1, color: None, grosor_pt: 0.0 }
    }

    fn regla_v(x: f32, y0: f32, y1: f32) -> ReglaVertical {
        ReglaVertical { x, y0, y1, color: None, grosor_pt: 0.0 }
    }

    /// (v0.54, REGLA 1b) Teléfono de juguete: cuerpo oscuro
    /// (100,100,110×250) con su pantalla blanca (100,120,110×230,
    /// misma x y mismo ancho, fondo común) y 3 barras dentro de la
    /// pantalla. Las reglas verticales del cuerpo (x=100 y x=210,
    /// y 100..350) se prolongan 20 pt por encima de la pantalla
    /// (el bisel): sin el arreglo, la pantalla se comía como borde
    /// de celda y el teléfono quedaba como una losa oscura (p. 1
    /// del PDF de Chromium, teléfono 1). Con el arreglo, la pantalla
    /// contiene sus 3 barras y es capa de un compuesto: no se come.
    fn telefono_juguete() -> (DibujoVectorial, DibujoVectorial, Vec<DibujoVectorial>) {
        let oscuro = (60, 10, 30);
        let cuerpo = dibujo(
            100.0, 100.0, 110.0, 250.0, (0, 0, 0), Some(oscuro), false,
            Some(FormaNativa::Rectangulo), 1,
        );
        let pantalla = dibujo(
            100.0, 120.0, 110.0, 230.0, (0, 0, 0), Some((255, 255, 255)), false,
            Some(FormaNativa::Rectangulo), 2,
        );
        let barras: Vec<DibujoVectorial> = (0..3)
            .map(|k| {
                dibujo(
                    110.0, 140.0 + k as f32 * 40.0, 90.0, 8.0, (0, 0, 0),
                    Some((42, 32, 36)), false, None, 3 + k,
                )
            })
            .collect();
        (cuerpo, pantalla, barras)
    }

    fn reglas_de_cuerpo() -> (Vec<ReglaHorizontal>, Vec<ReglaVertical>) {
        (
            vec![regla_h(100.0, 100.0, 210.0), regla_h(350.0, 100.0, 210.0)],
            vec![regla_v(100.0, 100.0, 350.0), regla_v(210.0, 100.0, 350.0)],
        )
    }

    #[test]
    fn pantalla_blanca_con_barras_no_se_consume_por_arista_prolongada() {
        let (cuerpo, pantalla, barras) = telefono_juguete();
        let (reglas_h, reglas_v) = reglas_de_cuerpo();
        let mut dibujos = vec![cuerpo, pantalla.clone()];
        dibujos.extend(barras);
        assert!(
            !dibujo_consumido(
                &pantalla, &reglas_h, &reglas_v, &[], &[], &[], &dibujos, &[], 595.28, 841.89
            ),
            "la pantalla con sus barras dentro es capa de un compuesto, no borde de celda"
        );
    }

    #[test]
    fn pantalla_sola_si_se_consume_por_arista_prolongada() {
        // Control del test anterior: la misma pantalla, sin piezas
        // dentro, sigue siendo borde de celda (la regla no se
        // estrechó para las celdas de verdad).
        let (cuerpo, pantalla, _) = telefono_juguete();
        let (reglas_h, reglas_v) = reglas_de_cuerpo();
        let dibujos = vec![cuerpo, pantalla.clone()];
        assert!(
            dibujo_consumido(
                &pantalla, &reglas_h, &reglas_v, &[], &[], &[], &dibujos, &[], 595.28, 841.89
            ),
            "sin piezas dentro, la arista prolongada sigue siendo borde de celda"
        );
    }

    #[test]
    fn cuerpo_con_piezas_no_se_consume_por_contencion_mismo_color() {
        // (v0.54, REGLA 1a) El cuerpo está contenido en un relleno
        // del mismo color y estrictamente mayor (su marco exterior,
        // 90,90,130×270): sin el arreglo se comía como sombreado de
        // celda (p. 1 del PDF de Chromium, teléfonos 2–3). Con el
        // arreglo, el cuerpo contiene a su pantalla y sus barras y
        // es capa de un compuesto: no se come. El rótulo dentro
        // desactiva el rescate de banda/columna (como los rótulos
        // reales del mockup).
        let (cuerpo, pantalla, barras) = telefono_juguete();
        let (reglas_h, reglas_v) = reglas_de_cuerpo();
        let rellenos = vec![Relleno {
            x0: 90.0,
            y0: 90.0,
            x1: 220.0,
            y1: 360.0,
            color: (60, 10, 30),
            rect_original: None,
        }];
        let rotulo = fragmento(150.0, 200.0, 10.0, 40.0, "Ensayo");
        let mut dibujos = vec![cuerpo.clone()];
        dibujos.push(pantalla);
        dibujos.extend(barras);
        assert!(
            !dibujo_consumido(
                &cuerpo, &reglas_h, &reglas_v, &rellenos, &[], &[rotulo], &dibujos, &[], 595.28,
                841.89
            ),
            "el cuerpo con sus piezas dentro es capa de un compuesto, no sombreado de celda"
        );
    }

    #[test]
    fn sombreado_de_celda_sin_piezas_si_se_consume() {
        // Control de la REGLA 1a: el sombreado de un párrafo dentro
        // de una celda de cabecera (inset en un relleno del mismo
        // color y mayor, sin dibujos dentro — solo texto) sigue
        // consumiéndose. Es la guarda de las celdas de Cosmos y del
        // padrón.
        let sombreado = dibujo(
            100.0, 100.0, 180.0, 40.0, (0, 0, 0), Some((200, 200, 200)), false,
            Some(FormaNativa::Rectangulo), 1,
        );
        let rellenos = vec![Relleno {
            x0: 90.0,
            y0: 90.0,
            x1: 290.0,
            y1: 150.0,
            color: (200, 200, 200),
            rect_original: None,
        }];
        let texto = fragmento(110.0, 130.0, 10.0, 100.0, "Cabecera");
        let dibujos = vec![sombreado.clone()];
        assert!(
            dibujo_consumido(
                &sombreado, &[], &[], &rellenos, &[], &[texto], &dibujos, &[], 595.28, 841.89
            ),
            "el sombreado sin piezas dentro sigue siendo capa de celda"
        );
    }

    #[test]
    fn compuesto_marco_grande_no_puentea_entre_filas() {
        // (v0.54, REGLA 1c) Dos filas de teléfonos: 13 piezas
        // pequeñas por fila (10x10, hueco 5) + su marco grande
        // (200x300) que las contiene. Los marcos quedan a 5 pt
        // entre sí en vertical: con hueco 20 pt encadenan las dos
        // filas en un grupo de 605 pt de alto, que supera la región
        // (560) — en vez de descartarse entero (0 racimos, como las
        // pp. 7–11 del PDF de Chromium en v0.54 sin esta regla), el
        // grupo se parte por su hueco mayor (los 5 pt entre filas)
        // y cada fila es su propio racimo (14 piezas, 200x300,
        // cobertura > 0,5).
        let mut dibujos: Vec<DibujoVectorial> = Vec::new();
        let mut orden = 0u32;
        for fila in [100.0f32, 405.0] {
            let mut marco = dibujo(
                0.0,
                fila,
                200.0,
                300.0,
                (60, 10, 30),
                Some((60, 10, 30)),
                false,
                Some(crate::pdf_entrada::FormaNativa::Rectangulo),
                orden,
            );
            marco.orden = orden;
            orden += 1;
            dibujos.push(marco);
            for k in 0..13 {
                dibujos.push(dibujo(
                    10.0 + k as f32 * 15.0,
                    fila + 10.0,
                    10.0,
                    10.0,
                    (42, 32, 36),
                    Some((42, 32, 36)),
                    false,
                    None,
                    orden,
                ));
                orden += 1;
            }
        }
        let (salida, agrupados, racimos) =
            agrupar_compuestos_multicolor(&dibujos, &Config::default());
        assert_eq!((agrupados, racimos), (28, 2), "dos filas, dos racimos");
        assert_eq!(salida.len(), 2, "cada fila es un solo dibujo");
        for d in &salida {
            assert!((d.ancho_pt - 200.0).abs() < 0.1, "ancho={}", d.ancho_pt);
            assert!((d.alto_pt - 300.0).abs() < 0.1, "alto={}", d.alto_pt);
            assert!(d.grupo_multicolor.is_some(), "el racimo guarda sus piezas");
        }
    }

    #[test]
    fn compuesto_fila_de_cuatro_telefonos_agrupa() {
        // (v0.54, REGLA 1c) Una fila de cuatro teléfonos (4 marcos
        // de 125x260 + 7 piezas pequeñas cada uno, 521 pt de ancho
        // en total, cobertura ~0,98) es UN racimo: con el tope de
        // región en 500 pt se descartaba entera (p. 5 del PDF de
        // Chromium: 0 racimos, teléfonos despedazados).
        let mut dibujos: Vec<DibujoVectorial> = Vec::new();
        let mut orden = 0u32;
        for f in 0..4 {
            let fx = f as f32 * 132.0;
            dibujos.push(dibujo(
                fx,
                100.0,
                125.0,
                260.0,
                (60, 10, 30),
                Some((60, 10, 30)),
                false,
                Some(crate::pdf_entrada::FormaNativa::Rectangulo),
                orden,
            ));
            orden += 1;
            for k in 0..7 {
                dibujos.push(dibujo(
                    fx + 10.0 + k as f32 * 15.0,
                    110.0,
                    10.0,
                    10.0,
                    (42, 32, 36),
                    Some((42, 32, 36)),
                    false,
                    None,
                    orden,
                ));
                orden += 1;
            }
        }
        let (salida, agrupados, racimos) =
            agrupar_compuestos_multicolor(&dibujos, &Config::default());
        assert_eq!((agrupados, racimos), (32, 1), "la fila es un solo racimo");
        assert_eq!(salida.len(), 1);
        assert!((salida[0].ancho_pt - 521.0).abs() < 0.1, "ancho={}", salida[0].ancho_pt);
        assert!((salida[0].alto_pt - 260.0).abs() < 0.1, "alto={}", salida[0].alto_pt);
    }
}

#[cfg(test)]
mod pruebas_volcado_logos_cosmos {
    use super::*;

    /// Volcado diagnóstico v0.42, punto 1 (obligatorio): por cada
    /// trazo diminuto (lado <= 45 pt) de las pp. 1-6 del Cosmos, su
    /// forma clasificada, su clave de pintura, su tamaño y el tamaño
    /// del racimo por clave al que pertenecería (hueco <= 20 pt, la
    /// misma medida de la fase 1). Decide entre las tres hipótesis:
    /// (a) Rectangulo — descartada: ninguna pieza del logo es
    /// Rectangulo; (b) la clave de pintura parte el logo en
    /// subracimos < 20 — CONFIRMADA: la corona trae 24 piezas en 5
    /// claves (la mayor de 9) y el escudo 30 en 7 claves tras el pase
    /// denso; (c) el racimo por clave no llega a 20 — es el mismo
    /// hecho que (b): el máximo por clave es 9, así que bajar el
    /// mínimo a 12 o a 9 agruparía solo una clave y el logo seguiría
    /// partido en 5. Por eso la corrección es la fase 2: agrupar por
    /// proximidad ignorando la pintura y rasterizar cada trazo con su
    /// color. (v0.43, punto 7) La (a) queda matizada: las barras
    /// Rectangulo de relleno sólido totalmente dentro de la unión del
    /// racimo SÍ son parte del logo y se absorben (el escudo pasa de
    /// 30 a 32 piezas); las de solo trazo quedan fuera. Los miembros de un racimo logo se vuelcan como piezas
    /// (son los trazos crudos); un racimo denso de la fase 1 sale
    /// como un solo dibujo (sus piezas no se guardan) y se marca.
    #[test]
    fn volcado_trazos_diminutos_pp1_6() {
        let Some(ruta) = crate::ruta_cosmos_prueba() else {
            eprintln!("salto: NWISH_COSMOS_PDF no apunta a un Cosmos válido");
            return;
        };
        let bytes = std::fs::read(&ruta).unwrap();
        let pdf = crate::pdf_entrada_cifrado::leer_pdf(&bytes).unwrap();
        let clave = |d: &DibujoVectorial| {
            (
                d.color_trazo,
                d.grosor_pt.to_bits(),
                d.color_relleno,
                d.con_trazo,
                d.con_relleno,
            )
        };
        let hueco = |a: &DibujoVectorial, b: &DibujoVectorial| -> (f32, f32) {
            let gx = (a.x.max(b.x) - (a.x + a.ancho_pt).min(b.x + b.ancho_pt)).max(0.0);
            let gy = (a.y.max(b.y) - (a.y + a.alto_pt).min(b.y + b.alto_pt)).max(0.0);
            (gx, gy)
        };
        let mut logos: Vec<(u32, usize)> = Vec::new();
        for pag in pdf.paginas.iter().take(6) {
            eprintln!("=== PDF p.{}: {} dibujos ===", pag.numero, pag.dibujos.len());
            let mut piezas: Vec<&DibujoVectorial> = Vec::new();
            let mut en_logo: Vec<bool> = Vec::new();
            for d in &pag.dibujos {
                if let Some(m) = &d.grupo_multicolor {
                    logos.push((pag.numero, m.len()));
                    for mm in m {
                        piezas.push(mm);
                        en_logo.push(true);
                    }
                } else {
                    piezas.push(d);
                    en_logo.push(false);
                }
            }
            // Componentes por clave de pintura (hueco <= 20 pt).
            let n = piezas.len();
            let mut padre: Vec<usize> = (0..n).collect();
            fn raiz(padre: &mut Vec<usize>, mut i: usize) -> usize {
                while padre[i] != i {
                    padre[i] = padre[padre[i]];
                    i = padre[i];
                }
                i
            }
            for i in 0..n {
                for j in i + 1..n {
                    if clave(piezas[i]) != clave(piezas[j]) {
                        continue;
                    }
                    let (gx, gy) = hueco(piezas[i], piezas[j]);
                    if gx <= 20.0 && gy <= 20.0 {
                        let (ri, rj) = (raiz(&mut padre, i), raiz(&mut padre, j));
                        if ri != rj {
                            padre[rj] = ri;
                        }
                    }
                }
            }
            let mut tam: std::collections::HashMap<usize, usize> =
                std::collections::HashMap::new();
            for i in 0..n {
                *tam.entry(raiz(&mut padre, i)).or_default() += 1;
            }
            for (k, d) in piezas.iter().enumerate() {
                if d.ancho_pt > 45.0 || d.alto_pt > 45.0 {
                    continue;
                }
                eprintln!(
                    "p.{} pieza forma={:?} clave=({:?},grosor_bits={},relleno={:?},trazo={},relleno_on={}) caja={:.1},{:.1} {:.1}x{:.1} en_logo={} componente_por_clave={}",
                    pag.numero,
                    d.forma,
                    d.color_trazo,
                    d.grosor_pt.to_bits(),
                    d.color_relleno,
                    d.con_trazo,
                    d.con_relleno,
                    d.x,
                    d.y,
                    d.ancho_pt,
                    d.alto_pt,
                    en_logo[k],
                    tam[&raiz(&mut padre, k)]
                );
            }
        }
        // La corona (p. 1): 24 piezas en 5 claves, la mayor de 9,
        // ninguna Rectangulo. El escudo: 32 piezas, en las pp. 1-6
        // (v0.43, punto 7: 30 trazos + 2 barras Rectangulo 3,4x17,8
        // pt de relleno sólido totalmente dentro de la unión; las 2
        // barras de solo trazo quedan fuera del racimo).
        let p1 = &pdf.paginas[0];
        let corona = p1
            .dibujos
            .iter()
            .find(|d| d.grupo_multicolor.is_some())
            .expect("la corona debe formar racimo en la p. 1");
        let miembros = corona.grupo_multicolor.as_ref().unwrap();
        assert_eq!(miembros.len(), 24);
        assert!(miembros.iter().all(|m| m.forma != Some(FormaNativa::Rectangulo)));
        let mut por_clave: std::collections::HashMap<
            ((u8, u8, u8), u32, Option<(u8, u8, u8)>, bool, bool),
            usize,
        > = std::collections::HashMap::new();
        for m in miembros {
            *por_clave.entry(clave(m)).or_default() += 1;
        }
        assert_eq!(por_clave.len(), 5, "claves de pintura de la corona: {:?}", por_clave);
        assert_eq!(*por_clave.values().max().unwrap(), 9);
        let mut n_miembros: Vec<usize> = logos.iter().map(|(_, n)| *n).collect();
        n_miembros.sort_unstable();
        assert_eq!(n_miembros, vec![24, 32], "racimos logo en pp. 1-6: {:?}", logos);
    }
}

#[cfg(test)]
mod pruebas_formas_v051 {
    use super::*;

    fn dibujo_rect(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        trazo: (u8, u8, u8),
        grosor: f32,
        relleno: Option<(u8, u8, u8)>,
        con_trazo: bool,
        orden: u32,
    ) -> DibujoVectorial {
        DibujoVectorial {
            x,
            y,
            ancho_pt: w,
            alto_pt: h,
            color_trazo: trazo,
            grosor_pt: grosor,
            con_trazo,
            color_relleno: relleno,
            con_relleno: relleno.is_some(),
            forma: Some(FormaNativa::Rectangulo),
            polilineas: vec![vec![
                (w / 2.0, h),
                (0.0, h),
                (0.0, 0.0),
                (w, 0.0),
                (w, h),
                (w / 2.0, h),
            ]],
            orden,
            rect_original: None,
            grupo_multicolor: None,
            de_racimo: false,
        punteado: None,
        }
    }

    /// El rectángulo azul de la demo (camino que empieza en mitad del
    /// lado inferior, como lo exporta LibreOffice) se reconoce como
    /// rectángulo, no como imagen.
    #[test]
    fn rectangulo_camino_desde_mitad_de_lado() {
        let camino = vec![vec![
            (113.4, 85.05),
            (0.0, 85.05),
            (0.0, 0.0),
            (226.75, 0.0),
            (226.75, 85.05),
            (113.4, 85.05),
        ]];
        assert_eq!(clasificar_forma(&camino), Some(FormaNativa::Rectangulo));
    }

    /// Un triángulo con el camino empezando en mitad de la base sigue
    /// siendo triángulo.
    #[test]
    fn triangulo_camino_desde_mitad_de_lado() {
        let camino = vec![vec![
            (50.0, 0.0),
            (100.0, 0.0),
            (0.0, 100.0),
            (0.0, 0.0),
            (50.0, 0.0),
        ]];
        assert_eq!(clasificar_forma(&camino), Some(FormaNativa::Triangulo));
    }

    /// Un pentágono de verdad (5 esquinas) no se convierte en
    /// rectángulo ni en triángulo por quitar puntos; desde v0.66
    /// (R44) sale como forma libre con sus coordenadas, no imagen.
    #[test]
    fn pentagono_no_es_rectangulo() {
        let mut pts: Vec<(f32, f32)> = Vec::new();
        for k in 0..5 {
            let a = -std::f32::consts::FRAC_PI_2 + k as f32 * 2.0 * std::f32::consts::PI / 5.0;
            pts.push((50.0 + 50.0 * a.cos(), 50.0 + 50.0 * a.sin()));
        }
        pts.push(pts[0]);
        assert_eq!(clasificar_forma(&[pts]), Some(FormaNativa::Libre));
    }

    /// Una elipse (círculo de 64 puntos, r=50 y otro diminuto de
    /// r=5) sigue siendo elipse: quitar puntos casi colineales no la
    /// deshace.
    #[test]
    fn elipse_no_pierde_puntos() {
        for r in [50.0f32, 5.0] {
            let mut pts: Vec<(f32, f32)> = Vec::new();
            for k in 0..64 {
                let a = k as f32 * 2.0 * std::f32::consts::PI / 64.0;
                pts.push((r + r * a.cos(), r + r * a.sin()));
            }
            pts.push(pts[0]);
            assert_eq!(
                clasificar_forma(&[pts]),
                Some(FormaNativa::Elipse),
                "círculo r={r}"
            );
        }
    }

    /// Polilínea de un rectángulo de esquinas redondeadas como la
    /// deja el aplanador: lados rectos y 4 arcos de 16 muestras.
    fn polilinea_round_rect(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> Vec<(f32, f32)> {
        use std::f32::consts::PI;
        let mut pts: Vec<(f32, f32)> = Vec::new();
        let arco = |pts: &mut Vec<(f32, f32)>, cx: f32, cy: f32, a0: f32, a1: f32| {
            for k in 0..=16 {
                let a = a0 + (a1 - a0) * k as f32 / 16.0;
                pts.push((cx + r * a.cos(), cy + r * a.sin()));
            }
        };
        pts.push((x0 + r, y0));
        pts.push((x1 - r, y0));
        arco(&mut pts, x1 - r, y0 + r, -PI / 2.0, 0.0);
        pts.push((x1, y1 - r));
        arco(&mut pts, x1 - r, y1 - r, 0.0, PI / 2.0);
        pts.push((x0 + r, y1));
        arco(&mut pts, x0 + r, y1 - r, PI / 2.0, PI);
        pts.push((x0, y0 + r));
        arco(&mut pts, x0 + r, y0 + r, PI, 3.0 * PI / 2.0);
        pts.push(pts[0]);
        pts
    }

    /// (v0.61, R15) El panel ¡ATENCIÓN! de oficio (roundRect
    /// 504×44 r=6 de reportlab) es rectángulo, no imagen.
    #[test]
    fn rectangulo_redondeado_reportlab_es_rectangulo() {
        let pts = polilinea_round_rect(0.0, 0.0, 504.0, 44.0, 6.0);
        assert_eq!(clasificar_forma(&[pts]), Some(FormaNativa::Rectangulo));
        // Radio mayor (r=18 en el mismo panel) también.
        let pts = polilinea_round_rect(0.0, 0.0, 504.0, 44.0, 18.0);
        assert_eq!(clasificar_forma(&[pts]), Some(FormaNativa::Rectangulo));
    }

    /// (v0.61, R15) Un estadio (extremos totalmente redondos,
    /// r = h/2) no tiene tramo recto en los lados cortos: no es
    /// rectángulo redondeado; desde v0.66 (R44) es forma libre.
    #[test]
    fn estadio_no_es_rectangulo_redondeado() {
        use std::f32::consts::PI;
        let (x0, y0, x1, y1, r) = (0.0f32, 0.0, 504.0, 44.0, 22.0);
        let mut pts: Vec<(f32, f32)> = Vec::new();
        pts.push((x0 + r, y0));
        pts.push((x1 - r, y0));
        for k in 0..=16 {
            let a = -PI / 2.0 + PI * k as f32 / 16.0;
            pts.push((x1 - r + r * a.cos(), y0 + r + r * a.sin()));
        }
        pts.push((x0 + r, y1));
        for k in 0..=16 {
            let a = PI / 2.0 + PI * k as f32 / 16.0;
            pts.push((x0 + r + r * a.cos(), y0 + r + r * a.sin()));
        }
        pts.push(pts[0]);
        assert_eq!(clasificar_forma(&[pts]), Some(FormaNativa::Libre));
    }

    /// (v0.66, R44) Un conector en L (polilínea abierta no colineal)
    /// y un trazado de varios subcaminos son forma libre; un racimo
    /// que supera el tope de puntos sigue a imagen.
    #[test]
    fn conector_y_multicamino_son_forma_libre() {
        let ele = vec![vec![(0.0, 0.0), (50.0, 0.0), (50.0, 40.0)]];
        assert_eq!(clasificar_forma(&ele), Some(FormaNativa::Libre));
        let multi = vec![
            vec![(0.0, 0.0), (10.0, 10.0), (20.0, 0.0)],
            vec![(0.0, 20.0), (20.0, 20.0), (10.0, 30.0), (0.0, 20.0)],
        ];
        assert_eq!(clasificar_forma(&multi), Some(FormaNativa::Libre));
        let denso: Vec<(f32, f32)> = (0..=MAX_PUNTOS_FORMA_LIBRE)
            .map(|i| (i as f32, (i % 7) as f32))
            .collect();
        assert_eq!(clasificar_forma(&[denso]), None);
    }

    /// Relleno y trazo del mismo camino se fusionan en una sola forma
    /// con relleno y trazo (el rectángulo azul de la demo).
    #[test]
    fn fusionar_relleno_y_trazo_en_una_forma() {
        let mut dibujos = vec![
            dibujo_rect(184.2, 50.95, 226.75, 85.05, (0, 0, 0), 1.0, Some((46, 117, 182)), false, 10),
            dibujo_rect(184.2, 50.95, 226.75, 85.05, (31, 56, 100), 1.5, None, true, 11),
        ];
        fusionar_pintura_duplicada(&mut dibujos);
        assert_eq!(dibujos.len(), 1);
        let d = &dibujos[0];
        assert!(d.con_relleno && d.con_trazo);
        assert_eq!(d.color_relleno, Some((46, 117, 182)));
        assert_eq!(d.color_trazo, (31, 56, 100));
        assert!((d.grosor_pt - 1.5).abs() < 0.01);
        assert_eq!(d.orden, 10);
    }

    /// El mismo camino con un punto duplicado al cerrar (segmento de
    /// longitud cero, como el `l` final de la elipse de la demo) sigue
    /// siendo la misma geometría y se fusiona.
    #[test]
    fn fusionar_con_punto_duplicado_al_cerrar() {
        let mut dibujos = vec![
            dibujo_rect(184.2, 50.95, 226.75, 85.05, (0, 0, 0), 1.0, Some((46, 117, 182)), false, 10),
            dibujo_rect(184.2, 50.95, 226.75, 85.05, (31, 56, 100), 1.5, None, true, 11),
        ];
        // El segundo trae el punto de cierre duplicado.
        dibujos[1].polilineas[0].push((226.75 / 2.0, 85.05));
        fusionar_pintura_duplicada(&mut dibujos);
        assert_eq!(dibujos.len(), 1);
        assert!(dibujos[0].con_relleno && dibujos[0].con_trazo);
    }

    /// Misma caja pero distinto camino: dos formas distintas, no se
    /// fusionan.
    #[test]
    fn fusionar_no_toca_formas_distintas_misma_caja() {
        let mut dibujos = vec![
            dibujo_rect(100.0, 100.0, 50.0, 50.0, (0, 0, 0), 1.0, Some((200, 0, 0)), false, 1),
            dibujo_rect(100.0, 100.0, 50.0, 50.0, (0, 0, 0), 1.0, None, true, 2),
        ];
        // El segundo trae otro camino (triángulo) en la misma caja.
        dibujos[1].polilineas = vec![vec![(25.0, 50.0), (50.0, 50.0), (0.0, 0.0), (25.0, 50.0)]];
        dibujos[1].forma = Some(FormaNativa::Triangulo);
        fusionar_pintura_duplicada(&mut dibujos);
        assert_eq!(dibujos.len(), 2);
    }

    fn regla_h(y: f32, x0: f32, x1: f32) -> ReglaHorizontal {
        ReglaHorizontal { y, x0, x1, color: None, grosor_pt: 0.0 }
    }

    fn regla_v(x: f32, y0: f32, y1: f32) -> ReglaVertical {
        ReglaVertical { x, y0, y1, color: None, grosor_pt: 0.0 }
    }

    fn linea_roja_demo() -> DibujoVectorial {
        DibujoVectorial {
            x: 127.55,
            y: 237.2,
            ancho_pt: 340.15,
            alto_pt: 2.85,
            color_trazo: (192, 0, 0),
            grosor_pt: 2.25,
            con_trazo: true,
            color_relleno: None,
            con_relleno: false,
            forma: Some(FormaNativa::Linea),
            polilineas: vec![vec![(0.0, 2.85), (340.15, 0.0)]],
            orden: 26,
            rect_original: None,
            grupo_multicolor: None,
            de_racimo: false,
        punteado: None,
        }
    }

    /// Geometría de la p. 2 de la demo: rectángulo (borde inferior
    /// partido en dos tramos) y cuadro de texto (ídem). La línea roja
    /// NO es borde de tabla: ningún tramo tiene divisor vertical en
    /// su junta, así que no se consume.
    #[test]
    fn linea_suelta_junto_a_arista_partida_no_se_consume() {
        let d = linea_roja_demo();
        let reglas_h = vec![
            regla_h(50.95, 184.2, 410.95),
            regla_h(136.0, 184.2, 297.6),
            regla_h(136.0, 297.6, 410.95),
            regla_h(258.6, 127.5, 467.65),
            regla_h(329.45, 127.5, 297.6),
            regla_h(329.45, 297.6, 467.65),
        ];
        let reglas_v = vec![
            regla_v(184.2, 50.95, 136.0),
            regla_v(410.95, 50.95, 136.0),
            regla_v(127.5, 258.6, 329.45),
            regla_v(467.65, 258.6, 329.45),
        ];
        let dibujos = vec![d.clone()];
        assert!(!dibujo_consumido(
            &d, &reglas_h, &reglas_v, &[], &[], &[], &dibujos, &[], 595.28, 841.89
        ));
    }

    /// La misma línea SÍ se consume cuando la fila tiene su divisor
    /// vertical en la junta (borde real de tabla de 2 celdas).
    #[test]
    fn borde_de_fila_de_tabla_con_divisor_si_se_consume() {
        let d = linea_roja_demo();
        let reglas_h = vec![
            regla_h(136.0, 184.2, 297.6),
            regla_h(136.0, 297.6, 410.95),
        ];
        let reglas_v = vec![
            regla_v(184.2, 50.95, 136.0),
            regla_v(410.95, 50.95, 136.0),
            regla_v(297.6, 50.95, 200.0),
        ];
        let dibujos = vec![d.clone()];
        assert!(dibujo_consumido(
            &d, &reglas_h, &reglas_v, &[], &[], &[], &dibujos, &[], 595.28, 841.89
        ));
    }


    fn dibujo_prueba(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        trazo: (u8, u8, u8),
        relleno: Option<(u8, u8, u8)>,
        con_trazo: bool,
        forma: Option<FormaNativa>,
        orden: u32,
    ) -> DibujoVectorial {
        DibujoVectorial {
            x,
            y,
            ancho_pt: w,
            alto_pt: h,
            color_trazo: trazo,
            grosor_pt: 0.25,
            con_trazo,
            color_relleno: relleno,
            con_relleno: relleno.is_some(),
            forma,
            polilineas: vec![vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h), (0.0, 0.0)]],
            orden,
            rect_original: None,
            grupo_multicolor: None,
            de_racimo: false,
        punteado: None,
        }
    }


    /// (v0.72, R57) Racimo denso de diagrama: 8 cajas cerradas y
    /// trazos densos entrelazados en dos pinturas. Se descompone:
    /// cada caja sale forma propia (para llevar su nombre, R58) y
    /// el resto en formas libres por rachas de pintura.
    #[test]
    fn racimo_denso_con_cajas_se_descompone() {
        let mut miembros: Vec<DibujoVectorial> = Vec::new();
        for k in 0..8 {
            miembros.push(dibujo_prueba(
                60.0 + (k % 4) as f32 * 110.0,
                100.0 + (k / 4) as f32 * 60.0,
                60.0,
                20.0,
                (0, 0, 0),
                Some((255, 242, 204)),
                true,
                Some(FormaNativa::Libre),
                k as u32,
            ));
        }
        // Trazos densos entrelazados: 2 miembros de 2500 puntos.
        for (j, color) in [(0u32, (200, 0, 0)), (1, (0, 0, 200))] {
            let mut d = dibujo_prueba(50.0, 90.0, 450.0, 120.0, color, None, true, None, 10 + j);
            d.polilineas = vec![(0..2500)
                .map(|i| (i as f32 * 0.18, (i % 50) as f32 * 2.0))
                .collect()];
            miembros.push(d);
        }
        let mut racimo = dibujo_prueba(50.0, 90.0, 450.0, 120.0, (0, 0, 0), None, false, None, 0);
        racimo.polilineas = vec![];
        racimo.grupo_multicolor = Some(miembros);
        let salida = descomponer_racimo(&racimo, &[]).expect("el racimo denso con cajas se descompone");
        let cajas = salida.iter().filter(|d| !d.de_racimo).count();
        let hermanas = salida.iter().filter(|d| d.de_racimo).count();
        assert_eq!(cajas, 8, "cada caja sale forma propia");
        assert!(hermanas >= 2, "los trazos salen por rachas: {hermanas}");
        assert!(salida.iter().all(|d| d.forma.is_some()));
    }

    /// (v0.72, R57 guarda) Racimo pequeño de captura (pocos
    /// puntos): sigue imagen; descomponerlo regresaba la
    /// medición VERA sin ganancia visual.
    #[test]
    fn racimo_pequeno_sigue_imagen() {
        let mut miembros: Vec<DibujoVectorial> = Vec::new();
        for k in 0..10 {
            miembros.push(dibujo_prueba(
                60.0 + (k % 5) as f32 * 90.0,
                100.0 + (k / 5) as f32 * 60.0,
                60.0,
                20.0,
                (0, 0, 0),
                Some((255, 255, 255)),
                true,
                Some(FormaNativa::Libre),
                k as u32,
            ));
        }
        let mut racimo = dibujo_prueba(50.0, 90.0, 450.0, 120.0, (0, 0, 0), None, false, None, 0);
        racimo.polilineas = vec![];
        racimo.grupo_multicolor = Some(miembros);
        assert!(descomponer_racimo(&racimo, &[]).is_none());
    }
}
