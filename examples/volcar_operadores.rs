//! Vuelca los operadores de dibujo (m/l/re/S/f) del content stream de una
//! página, para ver si la tabla tiene líneas de borde dibujadas.
use lopdf::Document;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let ruta = &args[1];
    let pagina = args.get(2).and_then(|s| s.parse::<usize>().ok()).unwrap_or(1);
    let doc = Document::load(ruta).expect("no se pudo abrir el PDF");
    let paginas = doc.get_pages();
    let (_num, id) = paginas.iter().nth(pagina - 1).expect("página fuera de rango");
    let contenido = doc.get_page_content(*id).expect("sin contenido");
    let texto = String::from_utf8_lossy(&contenido);
    // Tokeniza y muestra solo operadores de trazado.
    let toks: Vec<&str> = texto.split_whitespace().collect();
    let mut i = 0;
    let mut pila: Vec<&str> = Vec::new();
    let mut n_lineas = 0;
    while i < toks.len() {
        let t = toks[i];
        match t {
            "m" | "l" | "re" | "S" | "s" | "f" | "f*" | "B" | "b" | "n" | "W" | "cm"
            | "q" | "Q" => {
                println!("{} {}", pila.join(" "), t);
                if t == "l" || t == "re" {
                    n_lineas += 1;
                }
                pila.clear();
            }
            _ => {
                pila.push(t);
                if pila.len() > 8 {
                    pila.remove(0);
                }
            }
        }
        i += 1;
    }
    println!("--- operadores de línea: {}", n_lineas);
}
