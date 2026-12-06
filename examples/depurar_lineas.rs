//! Depuración del orden de líneas (copia de trabajo basada en el
//! ejemplo del árbol principal): reproduce la ordenación por
//! estructura de agrupar_lineas y vuelca las líneas resultantes de
//! una página (y, nº de segmentos con hueco > 10 pt, primer texto).
//! Uso: depurar_lineas <pdf> <nº página>

use nwish::pdf_entrada::leer_pdf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&args[1]).expect("pdf");
    let pdf = leer_pdf(&bytes).expect("leer");
    let num: u32 = args[2].parse().unwrap();
    let pagina = pdf.paginas.iter().find(|p| p.numero == num).unwrap();
    println!(
        "pagina={} ancho={:.1} alto={:.1} frags={}",
        pagina.numero,
        pagina.ancho_efectivo(),
        pagina.alto_efectivo(),
        pagina.fragmentos.len()
    );
    let mut frags = pagina.fragmentos.clone();
    frags.retain(|f| !f.texto.trim().is_empty());
    let con_orden = frags.iter().filter(|f| f.orden_estructura.is_some()).count();
    println!("fragmentos={} con_orden={}", frags.len(), con_orden);
    let uso_estructura = con_orden > 0 && con_orden * 2 >= frags.len();
    println!("uso_estructura={}", uso_estructura);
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
    // Agrupa por base (tolerancia 2.5) buscando en todas las líneas.
    let mut lineas: Vec<(f32, Vec<(f32, f32, String)>)> = Vec::new();
    for f in &frags {
        if f.y > pagina.alto_efectivo() - 55.0 {
            continue;
        }
        let mut idx = None;
        for (k, (y, _)) in lineas.iter().enumerate() {
            if (f.y - *y).abs() <= 2.5 {
                idx = Some(k);
                break;
            }
        }
        match idx {
            Some(k) => lineas[k].1.push((f.x, f.ancho, f.texto.clone())),
            None => lineas.push((f.y, vec![(f.x, f.ancho, f.texto.clone())])),
        }
    }
    for (i, (y, frags)) in lineas.iter().enumerate() {
        // Segmentos como en segmentos_de_linea (hueco > 10 pt, en el
        // orden de los fragmentos de la línea).
        let mut nseg = 0usize;
        let mut fin_prev: Option<f32> = None;
        for (x, ancho, _) in frags {
            match fin_prev {
                Some(fin) if *x - fin > 10.0 => nseg += 1,
                None => nseg += 1,
                _ => {}
            }
            fin_prev = Some(x + ancho);
        }
        let t: String = frags
            .iter()
            .map(|(_, _, s)| s.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        println!(
            "linea {:2} y={:7.1} nseg={} x0={:6.1} {}",
            i,
            y,
            nseg,
            frags.first().map(|f| f.0).unwrap_or(0.0),
            t.chars().take(110).collect::<String>()
        );
    }
}
