//! Registro de logs y taxonomía de errores (v0.34).
//!
//! Cuando un PDF está corrupto o no se puede convertir bien, el motor
//! ya no falla en silencio ni con un error genérico: cada fallo lleva
//! un código (E001–E010), un mensaje que una persona entiende y qué
//! puede hacer, y queda registrado con hora, nivel y contexto
//! (archivo, página, función).
//!
//! El log sale por stderr durante la conversión y, con el flag del CLI
//! `--log archivo.log`, se escribe también a ese archivo. El reporte
//! de conversión gana una sección de diagnóstico con el código.
//!
//! Diseño: `Registro` es una estructura normal (se puede crear una
//! local para probar sin tocar nada global) y hay una instancia
//! global protegida por Mutex para que las funciones libres de
//! `pdf_entrada` y `pdf_a_word` puedan registrar sin cambiar sus
//! firmas. No se añade ninguna dependencia: la hora se calcula de
//! `SystemTime` con el huso fijo de México (UTC-6, sin horario de
//! verano desde 2022).

use std::error::Error;
use std::fmt;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Nivel de una entrada del log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nivel {
    Info,
    Aviso,
    Error,
}

impl Nivel {
    pub fn etiqueta(&self) -> &'static str {
        match self {
            Nivel::Info => "INFO",
            Nivel::Aviso => "AVISO",
            Nivel::Error => "ERROR",
        }
    }
}

/// Código de error de la conversión (v0.34). Cada código tiene un
/// título en español y una acción recomendada para el usuario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodigoError {
    /// Error no clasificado (no se reconoció el motivo).
    Desconocido,
    /// No se pudo leer el archivo de entrada (no existe, sin permiso).
    ArchivoNoLegible,
    /// La cabecera %PDF está rota o el archivo no es un PDF.
    CabeceraRota,
    /// Tabla xref / tráiler corruptos y la reparación no los recuperó.
    XrefTrailer,
    /// El documento no trae páginas (ni siquiera tras reparar).
    SinPaginas,
    /// La reparación no recuperó contenido legible, o la mayoría de
    /// las páginas salió vacía (guardia de contenido, v0.19).
    SinContenidoLegible,
    /// PDF cifrado y sin contraseña que lo abra.
    CifradoSinContrasena,
    /// Stream truncado (sin `endstream`, datos cortados) o contenido
    /// de página procesado solo en parte.
    FlujoTruncado,
    /// Imagen con datos incompletos (muestras truncadas, rellenadas
    /// con ceros; puede verse negra).
    ImagenIncompleta,
    /// Límite de recursos: salida descomprimida o imagen mayor de
    /// 512 MB, dimensiones desbordadas.
    LimiteRecurso,
    /// No se pudo escribir el .docx de salida.
    EscrituraDocx,
}

impl CodigoError {
    pub fn codigo(&self) -> &'static str {
        match self {
            CodigoError::Desconocido => "E000",
            CodigoError::ArchivoNoLegible => "E001",
            CodigoError::CabeceraRota => "E002",
            CodigoError::XrefTrailer => "E003",
            CodigoError::SinPaginas => "E004",
            CodigoError::SinContenidoLegible => "E005",
            CodigoError::CifradoSinContrasena => "E006",
            CodigoError::FlujoTruncado => "E007",
            CodigoError::ImagenIncompleta => "E008",
            CodigoError::LimiteRecurso => "E009",
            CodigoError::EscrituraDocx => "E010",
        }
    }

    /// Código a partir de su texto ("E003" -> XrefTrailer).
    pub fn desde_codigo(texto: &str) -> Option<CodigoError> {
        match texto {
            "E000" => Some(CodigoError::Desconocido),
            "E001" => Some(CodigoError::ArchivoNoLegible),
            "E002" => Some(CodigoError::CabeceraRota),
            "E003" => Some(CodigoError::XrefTrailer),
            "E004" => Some(CodigoError::SinPaginas),
            "E005" => Some(CodigoError::SinContenidoLegible),
            "E006" => Some(CodigoError::CifradoSinContrasena),
            "E007" => Some(CodigoError::FlujoTruncado),
            "E008" => Some(CodigoError::ImagenIncompleta),
            "E009" => Some(CodigoError::LimiteRecurso),
            "E010" => Some(CodigoError::EscrituraDocx),
            _ => None,
        }
    }

    pub fn titulo(&self) -> &'static str {
        match self {
            CodigoError::Desconocido => "Error no clasificado",
            CodigoError::ArchivoNoLegible => "No se pudo leer el archivo",
            CodigoError::CabeceraRota => "Cabecera del PDF rota o ausente",
            CodigoError::XrefTrailer => "Tabla de referencias (xref) o tráiler corruptos",
            CodigoError::SinPaginas => "El PDF no trae páginas",
            CodigoError::SinContenidoLegible => "Sin contenido legible",
            CodigoError::CifradoSinContrasena => "PDF cifrado sin contraseña",
            CodigoError::FlujoTruncado => "Flujo de datos truncado",
            CodigoError::ImagenIncompleta => "Imagen con datos incompletos",
            CodigoError::LimiteRecurso => "Límite de recursos superado",
            CodigoError::EscrituraDocx => "No se pudo escribir el Word",
        }
    }

    /// Qué puede hacer la persona que convierte el PDF.
    pub fn que_hacer(&self) -> &'static str {
        match self {
            CodigoError::Desconocido => {
                "Prueba con otro PDF o comparte el archivo para revisarlo"
            }
            CodigoError::ArchivoNoLegible => {
                "Comprueba que el archivo existe y que la app tiene permiso para leerlo"
            }
            CodigoError::CabeceraRota => {
                "El archivo no parece un PDF válido: vuelve a descargarlo o a exportarlo desde su origen"
            }
            CodigoError::XrefTrailer => {
                "El archivo está dañado por dentro: vuelve a descargarlo o ábrelo en un visor y guárdalo de nuevo como PDF"
            }
            CodigoError::SinPaginas => {
                "El archivo no trae páginas que leer: vuelve a exportarlo desde su origen"
            }
            CodigoError::SinContenidoLegible => {
                "El archivo está tan dañado que no se pudo rescatar su texto ni sus imágenes: vuelve a descargarlo o a exportarlo; si es un escaneo, hará falta Nwish OCR"
            }
            CodigoError::CifradoSinContrasena => {
                "Vuelve a convertir indicando la contraseña del PDF (--password)"
            }
            CodigoError::FlujoTruncado => {
                "El archivo se cortó al descargarse o guardarse: vuelve a descargarlo completo"
            }
            CodigoError::ImagenIncompleta => {
                "La imagen quedó incompleta en el PDF original: revisa esa página en el Word y, si hace falta, vuelve a exportar el PDF"
            }
            CodigoError::LimiteRecurso => {
                "El PDF trae datos descomprimidos o imágenes demasiado grandes para procesar con seguridad: prueba con una versión más ligera del documento"
            }
            CodigoError::EscrituraDocx => {
                "Comprueba que hay espacio en el dispositivo y permiso para escribir en esa carpeta"
            }
        }
    }
}

/// Un error del motor con su código, su detalle y su contexto
/// (página, objeto o flujo cuando se sabe). Se muestra como
/// `E003 — Título: detalle. Qué hacer: ...`.
#[derive(Debug)]
pub struct ErrorNwish {
    pub codigo: CodigoError,
    pub detalle: String,
    pub contexto: String,
}

impl ErrorNwish {
    pub fn nuevo(codigo: CodigoError, detalle: impl Into<String>) -> Self {
        ErrorNwish {
            codigo,
            detalle: detalle.into(),
            contexto: String::new(),
        }
    }

    pub fn con_contexto(mut self, contexto: impl Into<String>) -> Self {
        self.contexto = contexto.into();
        self
    }

    /// Clasifica un mensaje de error ya existente por sus palabras
    /// conocidas (mensajes del propio motor y de lopdf). Si el mensaje
    /// ya trae un código E000–E010 al inicio, se respeta.
    pub fn clasificar(mensaje: &str) -> CodigoError {
        // El mensaje ya viene codificado ("E003 — ..."): respetarlo.
        if mensaje.len() >= 4 && mensaje.as_bytes()[0] == b'E' {
            if let Some(c) = CodigoError::desde_codigo(&mensaje[..4]) {
                return c;
            }
        }
        let m = mensaje;
        if m.contains("reparación completa imposible")
            || m.contains("Invalid file trailer")
            || m.contains("tabla de objetos corrupta")
            || m.contains("Invalid XRef")
            || m.contains("trailer")
            || m.contains("xref")
        {
            CodigoError::XrefTrailer
        } else if m.contains("reparación completa sin páginas")
            || m.contains("sin páginas")
        {
            CodigoError::SinPaginas
        } else if m.contains("no recuperó contenido legible")
            || m.contains("contenido legible")
        {
            CodigoError::SinContenidoLegible
        } else if m.contains("cifrado") || m.contains("contraseña") {
            CodigoError::CifradoSinContrasena
        } else if m.contains("sin endstream")
            || m.contains("endstream")
            || m.contains("truncado")
            || m.contains("contenido_truncado")
        {
            CodigoError::FlujoTruncado
        } else if m.contains("salida mayor de 512")
            || m.contains("demasiado grande")
            || m.contains("desbordad")
            || m.contains("excede el límite")
        {
            CodigoError::LimiteRecurso
        } else if m.contains("imagen") && m.contains("muestras") {
            CodigoError::ImagenIncompleta
        } else if m.contains("No such file")
            || m.contains("Permission denied")
            || m.contains("no se pudo leer el archivo")
            || m.contains("No existe el archivo")
        {
            CodigoError::ArchivoNoLegible
        } else if m.contains("%PDF") || m.contains("cabecera") {
            CodigoError::CabeceraRota
        } else {
            CodigoError::Desconocido
        }
    }

    /// Clasifica cualquier error (`Box<dyn Error>`, io::Error, lopdf...)
    /// por su texto. Un `ErrorNwish` ya clasificado se devuelve tal cual.
    pub fn de_error(error: &(dyn Error + 'static)) -> ErrorNwish {
        if let Some(ya) = error.downcast_ref::<ErrorNwish>() {
            return ErrorNwish {
                codigo: ya.codigo,
                detalle: ya.detalle.clone(),
                contexto: ya.contexto.clone(),
            };
        }
        let texto = error.to_string();
        let codigo = Self::clasificar(&texto);
        // io::Error trae su causa en el texto; por su tipo se afina.
        let codigo = if let Some(io) = error.downcast_ref::<std::io::Error>() {
            match io.kind() {
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
                    CodigoError::ArchivoNoLegible
                }
                _ => codigo,
            }
        } else {
            codigo
        };
        ErrorNwish::nuevo(codigo, texto)
    }

    /// Como `Box<dyn Error>` para devolverlo por los `Result` del motor.
    pub fn a_box(self) -> Box<dyn Error> {
        Box::new(self)
    }
}

impl fmt::Display for ErrorNwish {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.contexto.is_empty() {
            write!(
                f,
                "{} — {}: {}. Qué hacer: {}",
                self.codigo.codigo(),
                self.codigo.titulo(),
                self.detalle,
                self.codigo.que_hacer()
            )
        } else {
            write!(
                f,
                "{} — {} [{}]: {}. Qué hacer: {}",
                self.codigo.codigo(),
                self.codigo.titulo(),
                self.contexto,
                self.detalle,
                self.codigo.que_hacer()
            )
        }
    }
}

impl Error for ErrorNwish {}

/// Una línea del log.
#[derive(Debug, Clone)]
pub struct EntradaLog {
    pub hora: String,
    pub nivel: Nivel,
    pub codigo: Option<&'static str>,
    pub contexto: String,
    pub mensaje: String,
}

impl EntradaLog {
    /// `[11:23:45] AVISO [E005] (contenido) Solo 1 de 4 páginas...`
    pub fn formatear(&self) -> String {
        match (&self.codigo, self.contexto.is_empty()) {
            (Some(c), false) => format!(
                "[{}] {} [{}] ({}) {}",
                self.hora,
                self.nivel.etiqueta(),
                c,
                self.contexto,
                self.mensaje
            ),
            (Some(c), true) => format!(
                "[{}] {} [{}] {}",
                self.hora,
                self.nivel.etiqueta(),
                c,
                self.mensaje
            ),
            (None, false) => format!(
                "[{}] {} ({}) {}",
                self.hora,
                self.nivel.etiqueta(),
                self.contexto,
                self.mensaje
            ),
            (None, true) => format!(
                "[{}] {} {}",
                self.hora,
                self.nivel.etiqueta(),
                self.mensaje
            ),
        }
    }
}

/// Hora actual en formato HH:MM:SS (huso de México, UTC-6 fijo).
pub fn hora_actual() -> String {
    let seg = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    formatear_hora(seg)
}

/// HH:MM:SS a partir de segundos desde la época (UTC-6). Función pura
/// para poder probarla sin depender de la hora real.
pub fn formatear_hora(segundos_epoch: u64) -> String {
    let local = segundos_epoch.wrapping_add(18 * 3600) % 86_400;
    format!(
        "{:02}:{:02}:{:02}",
        local / 3600,
        (local % 3600) / 60,
        local % 60
    )
}

/// Registro de logs: guarda las entradas, las escribe por stderr y,
/// si se abrió un archivo, también allí.
pub struct Registro {
    entradas: Vec<EntradaLog>,
    archivo: Option<File>,
    /// Si es true, cada entrada también sale por stderr en el momento.
    pub a_stderr: bool,
}

impl Registro {
    pub fn nuevo() -> Self {
        Registro {
            entradas: Vec::new(),
            archivo: None,
            a_stderr: false,
        }
    }

    /// Abre el archivo de log (lo crea o lo vacía) y devuelve un
    /// registro que escribe en él.
    pub fn con_archivo(ruta: &Path) -> std::io::Result<Self> {
        Ok(Registro {
            entradas: Vec::new(),
            archivo: Some(File::create(ruta)?),
            a_stderr: true,
        })
    }

    pub fn registrar(
        &mut self,
        nivel: Nivel,
        codigo: Option<CodigoError>,
        contexto: &str,
        mensaje: &str,
    ) {
        let entrada = EntradaLog {
            hora: hora_actual(),
            nivel,
            codigo: codigo.map(|c| c.codigo()),
            contexto: contexto.to_string(),
            mensaje: mensaje.to_string(),
        };
        let linea = entrada.formatear();
        if let Some(f) = self.archivo.as_mut() {
            let _ = writeln!(f, "{}", linea);
            let _ = f.flush();
        }
        if self.a_stderr {
            eprintln!("{}", linea);
        }
        self.entradas.push(entrada);
    }

    pub fn contar(&self, nivel: Nivel) -> usize {
        self.entradas.iter().filter(|e| e.nivel == nivel).count()
    }

    pub fn entradas(&self) -> &[EntradaLog] {
        &self.entradas
    }
}

impl Default for Registro {
    fn default() -> Self {
        Self::nuevo()
    }
}

/// Instancia global del registro (v0.34): las funciones libres del
/// motor no cambian de firma y registran aquí.
static REGISTRO_GLOBAL: OnceLock<Mutex<Registro>> = OnceLock::new();

fn global() -> &'static Mutex<Registro> {
    REGISTRO_GLOBAL.get_or_init(|| {
        Mutex::new(Registro {
            entradas: Vec::new(),
            archivo: None,
            a_stderr: true,
        })
    })
}

/// Activa el archivo de log (`--log archivo.log` del CLI). Si no se
/// puede abrir, se devuelve el error y el log sigue solo por stderr.
pub fn iniciar_log(ruta: &Path) -> Result<(), String> {
    match File::create(ruta) {
        Ok(f) => {
            if let Ok(mut r) = global().lock() {
                r.archivo = Some(f);
            }
            Ok(())
        }
        Err(e) => Err(format!("no se pudo abrir el archivo de log {}: {}", ruta.display(), e)),
    }
}

pub fn log_info(codigo: Option<CodigoError>, contexto: &str, mensaje: &str) {
    if let Ok(mut r) = global().lock() {
        r.registrar(Nivel::Info, codigo, contexto, mensaje);
    }
}

pub fn log_aviso(codigo: Option<CodigoError>, contexto: &str, mensaje: &str) {
    if let Ok(mut r) = global().lock() {
        r.registrar(Nivel::Aviso, codigo, contexto, mensaje);
    }
}

pub fn log_error(codigo: Option<CodigoError>, contexto: &str, mensaje: &str) {
    if let Ok(mut r) = global().lock() {
        r.registrar(Nivel::Error, codigo, contexto, mensaje);
    }
}

/// (información, avisos, errores) registrados en el log global.
pub fn resumen_global() -> (usize, usize, usize) {
    match global().lock() {
        Ok(r) => (
            r.contar(Nivel::Info),
            r.contar(Nivel::Aviso),
            r.contar(Nivel::Error),
        ),
        Err(_) => (0, 0, 0),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn clasificar_reconoce_los_fallos_conocidos() {
        assert_eq!(
            ErrorNwish::clasificar("reparación completa imposible"),
            CodigoError::XrefTrailer
        );
        assert_eq!(
            ErrorNwish::clasificar("reparación completa sin páginas"),
            CodigoError::SinPaginas
        );
        assert_eq!(
            ErrorNwish::clasificar("la reparación no recuperó contenido legible"),
            CodigoError::SinContenidoLegible
        );
        assert_eq!(
            ErrorNwish::clasificar("Invalid file trailer"),
            CodigoError::XrefTrailer
        );
        assert_eq!(
            ErrorNwish::clasificar(
                "El PDF está dañado y no se pudo leer (tabla de objetos corrupta)"
            ),
            CodigoError::XrefTrailer
        );
        assert_eq!(
            ErrorNwish::clasificar("zlib: salida mayor de 512 MiB"),
            CodigoError::LimiteRecurso
        );
        assert_eq!(
            ErrorNwish::clasificar("imagen demasiado grande (más de 512 MB de muestras)"),
            CodigoError::LimiteRecurso
        );
        assert_eq!(
            ErrorNwish::clasificar("No such file or directory (os error 2)"),
            CodigoError::ArchivoNoLegible
        );
        assert_eq!(
            ErrorNwish::clasificar("algo raro que nunca se vio"),
            CodigoError::Desconocido
        );
    }

    #[test]
    fn clasificar_respeta_un_codigo_que_ya_viene() {
        assert_eq!(
            ErrorNwish::clasificar("E006 — PDF cifrado sin contraseña: hace falta la contraseña. Qué hacer: ..."),
            CodigoError::CifradoSinContrasena
        );
    }

    #[test]
    fn error_nwish_se_muestra_con_codigo_y_que_hacer() {
        let e = ErrorNwish::nuevo(CodigoError::XrefTrailer, "la reparación completa no pudo reconstruir la tabla")
            .con_contexto("carga del PDF");
        let texto = e.to_string();
        assert!(texto.starts_with("E003 — Tabla de referencias"));
        assert!(texto.contains("[carga del PDF]"));
        assert!(texto.contains("Qué hacer:"));
        assert!(texto.contains("vuelve a descargarlo"));
    }

    #[test]
    fn de_error_no_reclasifica_un_error_nwish() {
        let original = ErrorNwish::nuevo(CodigoError::SinPaginas, "sin páginas tras reparar");
        let reclasificado = ErrorNwish::de_error(&original);
        assert_eq!(reclasificado.codigo, CodigoError::SinPaginas);
        assert_eq!(reclasificado.detalle, "sin páginas tras reparar");
    }

    #[test]
    fn hora_en_huso_de_mexico() {
        // Época 0 = 1970-01-01 00:00 UTC = 18:00 del día anterior en México.
        assert_eq!(formatear_hora(0), "18:00:00");
        assert_eq!(formatear_hora(6 * 3600), "00:00:00");
        assert_eq!(formatear_hora(12 * 3600 + 34 * 60 + 56), "06:34:56");
    }

    #[test]
    fn registro_local_formatea_y_cuenta_sin_salida() {
        let mut r = Registro::nuevo();
        r.registrar(Nivel::Info, None, "CLI", "inicio de la conversión");
        r.registrar(
            Nivel::Aviso,
            Some(CodigoError::SinContenidoLegible),
            "contenido",
            "Solo 1 de 4 páginas aportaron contenido legible",
        );
        r.registrar(
            Nivel::Error,
            Some(CodigoError::XrefTrailer),
            "carga del PDF",
            "la reparación completa no pudo reconstruir la tabla",
        );
        assert_eq!(r.contar(Nivel::Info), 1);
        assert_eq!(r.contar(Nivel::Aviso), 1);
        assert_eq!(r.contar(Nivel::Error), 1);
        let linea = r.entradas()[1].formatear();
        assert!(linea.contains("AVISO [E005] (contenido) Solo 1 de 4"));
        let linea_error = r.entradas()[2].formatear();
        assert!(linea_error.contains("ERROR [E003] (carga del PDF)"));
    }

    #[test]
    fn todos_los_codigos_tienen_titulo_y_accion() {
        for c in [
            CodigoError::Desconocido,
            CodigoError::ArchivoNoLegible,
            CodigoError::CabeceraRota,
            CodigoError::XrefTrailer,
            CodigoError::SinPaginas,
            CodigoError::SinContenidoLegible,
            CodigoError::CifradoSinContrasena,
            CodigoError::FlujoTruncado,
            CodigoError::ImagenIncompleta,
            CodigoError::LimiteRecurso,
            CodigoError::EscrituraDocx,
        ] {
            assert!(!c.titulo().is_empty(), "sin título: {:?}", c);
            assert!(!c.que_hacer().is_empty(), "sin acción: {:?}", c);
            assert_eq!(CodigoError::desde_codigo(c.codigo()), Some(c));
        }
    }
}
