//! Motor offline de conversión Word (.docx) a PDF, en Rust.
//! Canal completo: leer .docx -> modelo -> diseño -> PDF.

pub mod diseno;
pub mod docx;
pub mod docx_salida;
pub mod estructura;
pub mod estilos;
pub mod fuentes;
pub mod modelo;
pub mod numeracion;
pub mod pdf;
pub mod pdf_a_word;
pub mod pdf_entrada;
pub mod raster;
pub mod reconstruccion;
pub mod registro_logs;
pub mod verificacion;
pub mod verificacion_visual;
pub mod verificacion_render;
pub mod vera_ojos;
pub mod pdf_reparacion;
pub mod vera;
pub mod relaciones;
pub mod config;
pub mod orden_ppr;
pub mod documento_logico;
pub mod lineas;
pub mod pdf_entrada_color;
pub mod pdf_entrada_filtros;
pub mod pdf_entrada_formularios;
pub mod pdf_entrada_cifrado;
pub mod pdf_entrada_cifrado_aes;
pub mod pdf_entrada_texto;
pub mod pdf_entrada_dibujos;
pub mod reconstruccion_listas;
pub mod reconstruccion_figuras;
pub mod reconstruccion_encabezado_pie;
pub mod reconstruccion_parrafos;
pub mod reconstruccion_tablas;
pub mod reconstruccion_orden;
pub mod reconstruccion_paginas;
pub mod pdf_entrada_imagenes;
pub mod pdf_entrada_interprete;
mod anchos_base;

use std::error::Error;
use std::path::Path;

/// Convierte un .docx (bytes) en un PDF (bytes).
pub fn convertir_docx_a_pdf(
    bytes: &[u8],
    fuentes: &fuentes::Fuentes,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut documento = docx::leer_docx(bytes)?;
    let paginas = diseno::diseniar(&mut documento, fuentes);
    pdf::escribir_pdf(&paginas, &documento, fuentes)
}

/// Convierte un archivo .docx en un archivo PDF.
/// Devuelve el número de páginas del PDF y los avisos.
pub fn convertir_archivo(
    entrada: &Path,
    salida: &Path,
    fuentes: &fuentes::Fuentes,
) -> Result<(usize, Vec<String>), Box<dyn Error>> {
    let bytes = std::fs::read(entrada)?;
    let mut documento = docx::leer_docx(&bytes)?;
    let paginas = diseno::diseniar(&mut documento, fuentes);
    let avisos = documento.avisos.clone();
    let n = paginas.len();
    let pdf = pdf::escribir_pdf(&paginas, &documento, fuentes)?;
    std::fs::write(salida, pdf)?;
    Ok((n, avisos))
}

/// Ruta del PDF de prueba del Cosmos para los tests que lo necesitan (v0.46).
/// Variable de entorno `NWISH_COSMOS_PDF`; si no está puesta o el archivo no
/// existe, el test que la use se salta en vez de fallar: el repositorio es
/// reproducible sin ese archivo, que no forma parte del repo.
#[cfg(test)]
pub(crate) fn ruta_cosmos_prueba() -> Option<std::path::PathBuf> {
    let ruta = std::env::var("NWISH_COSMOS_PDF").ok()?;
    let ruta = std::path::PathBuf::from(ruta);
    if ruta.is_file() {
        Some(ruta)
    } else {
        None
    }
}
