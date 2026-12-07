//! Prueba del aviso de progreso: convierte un PDF e imprime cada evento.
//! Uso: cargo run --release --example probar_progreso -- entrada.pdf
use nwish::config::Config;
use nwish::pdf_a_word::convertir_pdf_a_word_con_config;
use nwish::progreso::Observador;

fn main() {
    let ruta = std::env::args().nth(1).expect("falta el PDF");
    let bytes = std::fs::read(ruta).expect("no se pudo leer el PDF");
    let mut config = Config::default();
    config.progreso = Observador::nuevo(|e| {
        println!("{:?} pagina {}/{} bloques {:?}", e.etapa, e.pagina, e.total, e.bloques);
    });
    let (docx, _) = convertir_pdf_a_word_con_config(&bytes, None, config).expect("fallo");
    println!("docx: {} bytes", docx.len());
}
