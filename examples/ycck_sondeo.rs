// Sondeo temporal v0.38: decodifica JPEGs YCCK con el mismo decoder
// que el motor y prueba permutaciones de canales contra la verdad
// de MuPDF (medias medidas por separado con fitz).
use std::fs;

fn quitar_app14(datos: &[u8]) -> Vec<u8> {
    let mut i = 2usize;
    while i + 4 <= datos.len() {
        if datos[i] != 0xFF { i += 1; continue; }
        let m = datos[i + 1];
        if m == 0xD8 || m == 0xD9 || (0xD0..=0xD7).contains(&m) { i += 2; continue; }
        let len = u16::from_be_bytes([datos[i + 2], datos[i + 3]]) as usize;
        if len < 2 || i + 2 + len > datos.len() { break; }
        if m == 0xEE && len >= 14 && &datos[i + 4..i + 9] == b"Adobe" {
            let mut s = Vec::with_capacity(datos.len() - 2 - len);
            s.extend_from_slice(&datos[..i]);
            s.extend_from_slice(&datos[i + 2 + len..]);
            return s;
        }
        if m == 0xDA { break; }
        i += 2 + len;
    }
    datos.to_vec()
}

fn q(v: f32) -> u8 { v.clamp(0.0, 255.0).round() as u8 }

fn media(rgb: &[u8]) -> (u32, u32, u32) {
    let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
    for px in rgb.chunks_exact(3) { r += px[0] as u64; g += px[1] as u64; b += px[2] as u64; n += 1; }
    ((r / n) as u32, (g / n) as u32, (b / n) as u32)
}

fn main() {
    let casos: [(&str, &str, (u32, u32, u32)); 6] = [
        ("/tmp/pdfp1-000.jpg", "PORTADA", (119, 120, 116)),
        ("/tmp/p16-000.jpg", "FIG1.2", (18, 22, 25)),
        ("/tmp/p16-001.jpg", "FIG1.3", (195, 209, 222)),
        ("/tmp/p19-000.jpg", "VENUS1", (68, 74, 33)),
        ("/tmp/p19-001.jpg", "VENUS2", (62, 67, 29)),
        ("/tmp/p183-000.jpg", "IMG283", (50, 161, 145)),
    ];
    for (ruta, nombre, gt) in casos {
        let datos = fs::read(ruta).unwrap();
        let sin = quitar_app14(&datos);
        let mut dec = jpeg_decoder::Decoder::new(std::io::Cursor::new(&sin));
        dec.read_info().unwrap();
        let info = dec.info().unwrap();
        let muestras = dec.decode().unwrap();
        let n = muestras.len() / 4;
        let mut ch_mean = [0u64; 4];
        for px in muestras.chunks_exact(4) {
            for i in 0..4 { ch_mean[i] += px[i] as u64; }
        }
        let ch_mean: Vec<u32> = ch_mean.iter().map(|v| (v / n as u64) as u32).collect();
        println!("{} fmt={:?} {}x{} medias-canales={:?} GT={:?}", nombre, info.pixel_format, info.width, info.height, ch_mean, gt);
        // probar las 24 permutaciones (Y,Cb,Cr,K) con atenuador K
        let mut mejores: Vec<(u32, [usize; 4], (u32, u32, u32))> = vec![];
        let mut perm = [0usize, 1, 2, 3];
        loop {
            let (yi, cbi, cri, ki) = (perm[0], perm[1], perm[2], perm[3]);
            let mut rgb = Vec::with_capacity(n * 3);
            for px in muestras.chunks_exact(4) {
                let (y, cb, cr, k) = (px[yi] as f32, px[cbi] as f32, px[cri] as f32, px[ki] as f32);
                let f = (255.0 - k) / 255.0;
                rgb.push(q((y + 1.402 * (cr - 128.0)) * f));
                rgb.push(q((y - 0.34414 * (cb - 128.0) - 0.71414 * (cr - 128.0)) * f));
                rgb.push(q((y + 1.772 * (cb - 128.0)) * f));
            }
            let m = media(&rgb);
            let err = m.0.abs_diff(gt.0) + m.1.abs_diff(gt.1) + m.2.abs_diff(gt.2);
            mejores.push((err, perm, m));
            if !next_permutation(&mut perm) { break; }
        }
        mejores.sort();
        for (err, perm, m) in mejores.iter().take(3) {
            println!("    perm {:?} -> {:?} err={}", perm, m, err);
        }
    }
}

fn next_permutation(a: &mut [usize; 4]) -> bool {
    let mut i = 3;
    loop {
        if i == 0 { return false; }
        if a[i - 1] < a[i] { break; }
        i -= 1;
    }
    let mut j = 3;
    while a[j] <= a[i - 1] { j -= 1; }
    a.swap(i - 1, j);
    a[i..].reverse();
    true
}
