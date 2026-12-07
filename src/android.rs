//! Puente JNI para la app Android de Nwish (v0.50).
//!
//! Solo se compila con la característica `android`. Expone una función
//! nativa a Kotlin (`com.solais22.nwish.motor.Motor.convertir`) que:
//!
//! 1. convierte el PDF de `entrada` en el .docx de `salida`;
//! 2. avisa del progreso al observador Kotlin (`alProgreso(etapa, página,
//!    total, bloques)`), en el mismo hilo que llama;
//! 3. devuelve un JSON con el resultado (siempre; nunca lanza excepciones
//!    de Java: los errores van en el JSON con su código E00x).

use crate::config::{Config, ModoSalida};
use crate::pdf_a_word::{convertir_pdf_a_word_con_config, ReporteConversion};
use crate::progreso::{Etapa, Evento, Observador, TipoBloque};
use crate::registro_logs::{CodigoError, ErrorNwish};
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::sys::{jint, jstring};
use jni::{JNIEnv, JavaVM};
use std::panic::AssertUnwindSafe;

/// Número de etapa que ve Kotlin (mismo orden que `Etapa`).
pub fn numero_de_etapa(e: Etapa) -> i32 {
    match e {
        Etapa::Leyendo => 0,
        Etapa::Armando => 1,
        Etapa::Escribiendo => 2,
        Etapa::Verificando => 3,
        Etapa::Listo => 4,
    }
}

/// Número de tipo de bloque que ve Kotlin (mismo orden que `TipoBloque`).
pub fn numero_de_bloque(b: TipoBloque) -> i8 {
    match b {
        TipoBloque::Titulo => 0,
        TipoBloque::Parrafo => 1,
        TipoBloque::Lista => 2,
        TipoBloque::Tabla => 3,
        TipoBloque::Imagen => 4,
        TipoBloque::Otro => 5,
    }
}

/// Escapa un texto para ponerlo dentro de una cadena JSON.
pub fn escapar_json(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

/// JSON de un resultado correcto o con aviso de cifrado.
pub fn json_de_reporte(r: &ReporteConversion) -> String {
    // Un PDF cifrado sin contraseña "termina" con un Word vacío: para la
    // app es un fallo con código E006, no un éxito.
    let (ok, codigo, mensaje) = match r.diagnostico_codigo {
        Some(c) if c == CodigoError::CifradoSinContrasena => {
            (false, Some(c.codigo()), r.diagnostico_detalle.clone())
        }
        _ => (true, None, String::new()),
    };
    let avisos: Vec<String> = r
        .avisos
        .iter()
        .map(|a| format!("\"{}\"", escapar_json(a)))
        .collect();
    format!(
        "{{\"ok\":{},\"codigo\":{},\"mensaje\":\"{}\",\"paginas\":{},\"tablas\":{},\"imagenes\":{},\"escaneadas\":{},\"avisos\":[{}]}}",
        ok,
        match codigo {
            Some(c) => format!("\"{}\"", c),
            None => "null".to_string(),
        },
        escapar_json(&mensaje),
        r.paginas,
        r.tablas,
        r.imagenes,
        r.paginas_escaneadas,
        avisos.join(",")
    )
}

/// JSON de un error de conversión.
pub fn json_de_error(e: &(dyn std::error::Error + 'static)) -> String {
    let en = ErrorNwish::de_error(e);
    format!(
        "{{\"ok\":false,\"codigo\":\"{}\",\"mensaje\":\"{}\",\"paginas\":0,\"tablas\":0,\"imagenes\":0,\"escaneadas\":0,\"avisos\":[]}}",
        en.codigo.codigo(),
        escapar_json(&en.to_string())
    )
}

/// Observador que reenvía cada aviso al objeto Kotlin.
fn observador_kotlin(vm: JavaVM, destino: GlobalRef) -> Observador {
    let vm = AssertUnwindSafe(vm);
    let destino = AssertUnwindSafe(destino);
    Observador::nuevo(move |e: &Evento| {
        if let Ok(mut env) = vm.0.attach_current_thread() {
            let bytes: Vec<u8> = e.bloques.iter().map(|b| numero_de_bloque(*b) as u8).collect();
            if let Ok(arr) = env.byte_array_from_slice(&bytes) {
                let _ = env.call_method(
                    destino.0.as_obj(),
                    "alProgreso",
                    "(III[B)V",
                    &[
                        JValue::Int(numero_de_etapa(e.etapa)),
                        JValue::Int(e.pagina as jint),
                        JValue::Int(e.total as jint),
                        JValue::Object(&JObject::from(arr)),
                    ],
                );
            }
            // Un error de Java en el observador no debe tumbar la
            // conversión: se limpia y se sigue.
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
        }
    })
}

fn cadena(env: &mut JNIEnv, s: &JString) -> Option<String> {
    if s.is_null() {
        return None;
    }
    env.get_string(s).ok().map(|j| j.into())
}

fn devolver(env: &mut JNIEnv, json: String) -> jstring {
    match env.new_string(json) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// `Motor.convertir(entrada, salida, contrasena, modo, observador): String`.
///
/// `modo`: 0 = fiel, 1 = limpio. `contrasena` y `observador` pueden ser null.
#[no_mangle]
pub extern "system" fn Java_com_solais22_nwish_motor_Motor_convertir(
    mut env: JNIEnv,
    _clase: JClass,
    entrada: JString,
    salida: JString,
    contrasena: JString,
    modo: jint,
    observador: JObject,
) -> jstring {
    let (Some(entrada), Some(salida)) = (cadena(&mut env, &entrada), cadena(&mut env, &salida))
    else {
        return devolver(
            &mut env,
            "{\"ok\":false,\"codigo\":\"E000\",\"mensaje\":\"Faltan las rutas de entrada o salida\",\"paginas\":0,\"tablas\":0,\"imagenes\":0,\"escaneadas\":0,\"avisos\":[]}".to_string(),
        );
    };
    let contrasena = cadena(&mut env, &contrasena);
    let mut config = Config::default();
    config.modo = if modo == 1 { ModoSalida::Limpio } else { ModoSalida::Fiel };
    if !observador.is_null() {
        if let (Ok(vm), Ok(global)) = (env.get_java_vm(), env.new_global_ref(&observador)) {
            config.progreso = observador_kotlin(vm, global);
        }
    }
    let json = match std::fs::read(&entrada) {
        Err(e) => json_de_error(&e),
        Ok(bytes) => match convertir_pdf_a_word_con_config(&bytes, contrasena.as_deref(), config) {
            Err(e) => json_de_error(e.as_ref()),
            Ok((docx, reporte)) => {
                if reporte.diagnostico_codigo == Some(CodigoError::CifradoSinContrasena) {
                    json_de_reporte(&reporte)
                } else {
                    match std::fs::write(&salida, docx) {
                        Ok(()) => json_de_reporte(&reporte),
                        Err(e) => json_de_error(&e),
                    }
                }
            }
        },
    };
    devolver(&mut env, json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapa_comillas_saltos_y_controles() {
        assert_eq!(escapar_json("a\"b\\c\nd\u{1}"), "a\\\"b\\\\c\\nd\\u0001");
    }

    #[test]
    fn numeros_de_etapa_y_bloque_son_estables() {
        assert_eq!(numero_de_etapa(Etapa::Leyendo), 0);
        assert_eq!(numero_de_etapa(Etapa::Listo), 4);
        assert_eq!(numero_de_bloque(TipoBloque::Titulo), 0);
        assert_eq!(numero_de_bloque(TipoBloque::Otro), 5);
    }

    #[test]
    fn el_json_de_un_reporte_limpio_es_ok() {
        let mut r = ReporteConversion::default();
        r.paginas = 3;
        r.avisos.push("uno \"dos\"".to_string());
        let j = json_de_reporte(&r);
        assert!(j.starts_with("{\"ok\":true,\"codigo\":null"));
        assert!(j.contains("\"paginas\":3"));
        assert!(j.contains("uno \\\"dos\\\""));
    }

    #[test]
    fn el_cifrado_sin_contrasena_es_un_fallo_e006() {
        let mut r = ReporteConversion::default();
        r.diagnostico_codigo = Some(CodigoError::CifradoSinContrasena);
        r.diagnostico_detalle = "hace falta la contraseña".to_string();
        let j = json_de_reporte(&r);
        assert!(j.starts_with("{\"ok\":false,\"codigo\":\"E006\""));
    }
}
