//! Aviso de progreso de la conversión PDF a Word (v0.50).
//!
//! La app que llama (por ejemplo la app Android de Nwish) registra un
//! observador en la `Config` y recibe un `Evento` al empezar cada etapa
//! y al terminar de armar cada página. El evento de una página trae la
//! lista de bloques que salieron de ella (título, párrafo, lista, tabla,
//! imagen), que alcanza para dibujar una miniatura esquemática del Word
//! que se va construyendo. Sin observador no cuesta nada: la conversión
//! se comporta exactamente igual que antes.

use crate::documento_logico::{Bloque, Estilo};
use std::fmt;
use std::sync::Arc;

/// Etapa de la conversión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Etapa {
    /// Se lee el PDF (texto, imágenes, dibujos).
    Leyendo,
    /// Se arma el documento página por página.
    Armando,
    /// Se escribe el .docx.
    Escribiendo,
    /// Se verifica el .docx contra el PDF.
    Verificando,
    /// Conversión terminada.
    Listo,
}

/// Tipo de bloque, a la medida de una miniatura.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoBloque {
    Titulo,
    Parrafo,
    Lista,
    Tabla,
    Imagen,
    Otro,
}

/// Un aviso de progreso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evento {
    pub etapa: Etapa,
    /// Página recién armada (1..=total); 0 fuera de la etapa `Armando`.
    pub pagina: u32,
    /// Páginas que se van a armar.
    pub total: u32,
    /// Bloques de la página recién armada, en orden de lectura.
    pub bloques: Vec<TipoBloque>,
}

/// Función que recibe los avisos.
pub type FuncionProgreso = dyn Fn(&Evento) + Send + Sync + std::panic::RefUnwindSafe;

/// Observador opcional que viaja en la `Config`.
#[derive(Clone, Default)]
pub struct Observador(Option<Arc<FuncionProgreso>>);

impl Observador {
    /// Observador que llama a `f` en cada aviso.
    pub fn nuevo<F>(f: F) -> Self
    where
        F: Fn(&Evento) + Send + Sync + std::panic::RefUnwindSafe + 'static,
    {
        Observador(Some(Arc::new(f)))
    }

    /// ¿Hay alguien escuchando?
    pub fn activo(&self) -> bool {
        self.0.is_some()
    }

    /// Envía un aviso (no hace nada sin observador).
    pub fn avisar(&self, evento: Evento) {
        if let Some(f) = &self.0 {
            f(&evento);
        }
    }

    /// Aviso de etapa, sin página.
    pub fn etapa(&self, etapa: Etapa, total: u32) {
        if self.activo() {
            self.avisar(Evento {
                etapa,
                pagina: 0,
                total,
                bloques: Vec::new(),
            });
        }
    }
}

impl fmt::Debug for Observador {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.activo() {
            f.write_str("Observador(activo)")
        } else {
            f.write_str("Observador(ninguno)")
        }
    }
}

/// Tipo de miniatura de un bloque del documento.
pub fn tipo_de_bloque(b: &Bloque) -> TipoBloque {
    match b {
        Bloque::Parrafo { estilo, lista, .. } => {
            if *estilo != Estilo::Normal {
                TipoBloque::Titulo
            } else if lista.is_some() {
                TipoBloque::Lista
            } else {
                TipoBloque::Parrafo
            }
        }
        Bloque::Tabla { .. } => TipoBloque::Tabla,
        Bloque::Imagen { .. }
        | Bloque::FilaImagenes { .. }
        | Bloque::ImagenAnclada { .. } => TipoBloque::Imagen,
        _ => TipoBloque::Otro,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn sin_observador_no_hace_nada() {
        let o = Observador::default();
        assert!(!o.activo());
        o.etapa(Etapa::Leyendo, 3);
    }

    #[test]
    fn el_observador_recibe_los_avisos_en_orden() {
        let visto = Arc::new(Mutex::new(Vec::new()));
        let v2 = visto.clone();
        let o = Observador::nuevo(move |e| v2.lock().unwrap().push((e.etapa, e.pagina)));
        o.etapa(Etapa::Leyendo, 2);
        o.avisar(Evento {
            etapa: Etapa::Armando,
            pagina: 1,
            total: 2,
            bloques: vec![TipoBloque::Titulo],
        });
        let v = visto.lock().unwrap();
        assert_eq!(v[0], (Etapa::Leyendo, 0));
        assert_eq!(v[1], (Etapa::Armando, 1));
    }

    #[test]
    fn la_config_con_observador_se_clona_y_se_imprime() {
        let mut c = crate::config::Config::default();
        assert_eq!(format!("{:?}", c.progreso), "Observador(ninguno)");
        c.progreso = Observador::nuevo(|_| {});
        assert!(c.clone().progreso.activo());
    }
}
