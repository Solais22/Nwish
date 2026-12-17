//! Descifrado AES-256 de PDFs (V=5, R=5 y R=6) — v0.44.
//!
//! lopdf 0.31 solo descifra el manejador estándar RC4 (V=1/2, R=2/3):
//! su `encryption.rs` rechaza V>2/R>3. Este módulo cubre el hueco para
//! el cifrado estándar AES-256, siguiendo el mismo recorrido que
//! `Document::decrypt` de lopdf: buscar el id del diccionario Encrypt,
//! leer `EncryptMetadata` (por defecto true), derivar la clave,
//! recorrer `doc.objects` (saltando el diccionario Encrypt y el stream
//! Metadata si no va cifrado), descifrar los String/Stream y quitar
//! /Encrypt del trailer. Con una diferencia deliberada respecto a
//! lopdf: aquí se baja también a las cadenas anidadas en diccionarios
//! y arrays (las de /Info, anotaciones...), porque en el archivo van
//! cifradas igual; lopdf las deja cifradas y salen como basura en los
//! metadatos del Word (título/autor ilegibles).
//!
//! Algoritmos (ISO 32000-2, §7.6.4.3, Algoritmos 2.A y 2.B; el
//! manejador estándar, /Filter /Standard):
//!
//! * La contraseña llega como bytes UTF-8 del `&str`, truncada a 127
//!   bytes. (La especificación pide además SASLprep antes de pasar a
//!   UTF-8; no se aplica: qpdf tampoco lo aplica y las contraseñas
//!   ASCII — el caso cubierto por los fixtures — no cambian. Ver el
//!   residual en el informe de v0.44.)
//! * R=5: la clave intermedia es un solo SHA-256
//!   (contraseña + sal de validación/clave [+ U de 48 bytes si es la
//!   contraseña de propietario]).
//! * R=6: Algoritmo 2.B iterativo: K = SHA-256(pw + sal + udata); en
//!   cada vuelta se cifra (pw + K + udata) x64 con AES-128-CBC
//!   (clave K[0..16], IV K[16..32]) y se re-hace el hash con
//!   SHA-256/384/512 según (suma de los 16 primeros bytes de E) mod 3;
//!   se para cuando vuelta >= 64 y último byte de E <= vuelta - 32.
//! * Validación: el hash con la sal de validación debe coincidir con
//!   los 32 primeros bytes de /U (usuario) o de /O (propietario, con
//!   la U de 48 bytes como tercer sumando). La clave de archivo sale
//!   de descifrar /UE o /OE con AES-256-CBC, IV cero y sin relleno,
//!   usando el hash con la sal de clave.
//! * Los datos (V=5 no usa clave por objeto): cada string/stream
//!   cifrado lleva su IV en los 16 primeros bytes, va en AES-256-CBC
//!   con la clave de archivo y se quita el relleno PKCS#7.
//! * /Perms va en AES-256-ECB con la clave de archivo (16 bytes:
//!   P en little-endian, 0xFF x4, 'T'/'F' según EncryptMetadata,
//!   "adb", 4 bytes aleatorios); se lee P de ahí si sale barato.
//!
//! Dependencias libres (piezas básicas, MIT/Apache): el primitivo AES
//! (`aes`) y los hashes SHA-2 (`sha2`). El CBC, la derivación de
//! claves, el recorrido del documento y la validación son código
//! nuestro. No se copia código de ningún otro conversor.

use lopdf::{Document, Object};
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::error::Error;
use std::fmt;

use aes::{Aes128, Aes256};
use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};

/// Error de descifrado AES.
#[derive(Debug)]
pub enum ErrorAes {
    /// No hay diccionario /Encrypt (el documento no está cifrado).
    SinDiccionarioEncrypt,
    /// Falta una entrada del diccionario (/U, /O, /UE, /OE, /R...).
    EntradaFaltante(&'static str),
    /// Una entrada tiene un tipo inesperado.
    TipoInvalido(&'static str),
    /// V o R fuera de lo que cubre este módulo (solo V=5, R=5/6).
    NoSoportado(&'static str),
    /// La contraseña no es ni la de usuario ni la de propietario.
    ContrasenaIncorrecta,
}

impl fmt::Display for ErrorAes {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            ErrorAes::SinDiccionarioEncrypt => {
                write!(f, "el documento no trae diccionario /Encrypt")
            }
            ErrorAes::EntradaFaltante(e) => {
                write!(f, "falta la entrada {} en el diccionario /Encrypt", e)
            }
            ErrorAes::TipoInvalido(e) => {
                write!(f, "la entrada {} tiene un tipo inesperado", e)
            }
            ErrorAes::NoSoportado(e) => write!(f, "cifrado no soportado: {}", e),
            ErrorAes::ContrasenaIncorrecta => {
                write!(f, "la contraseña no abrió el archivo")
            }
        }
    }
}

impl Error for ErrorAes {}

/// ¿El diccionario /Encrypt del documento es AES-256 (V=5)?
/// Si no hay /Encrypt o no es V=5, el llamador usa el camino RC4 de
/// lopdf (o el camino de error actual).
pub(crate) fn es_v5(doc: &Document) -> bool {
    match doc.get_encrypted() {
        Ok(d) => d
            .get(b"V")
            .and_then(|o| o.as_i64())
            .map(|v| v == 5)
            .unwrap_or(false),
        Err(_) => false,
    }
}

/// AES-256-CBC, sin relleno: `datos` debe ser múltiplo de 16 bytes.
/// El IV se pasa aparte. Se usa para /UE, /OE (IV cero) y para el
/// interior de cada string/stream (el IV va en los datos, fuera).
fn aes256_cbc_descifrar_sin_relleno(
    clave: &[u8],
    iv: &[u8; 16],
    datos: &[u8],
) -> Vec<u8> {
    let cifrador = Aes256::new_from_slice(clave).expect("clave AES-256 de 32 bytes");
    let mut salida = Vec::with_capacity(datos.len());
    let mut previo: [u8; 16] = *iv;
    for bloque in datos.chunks_exact(16) {
        let mut b = GenericArray::from_slice(bloque).to_owned();
        cifrador.decrypt_block(&mut b);
        for i in 0..16 {
            b[i] ^= previo[i];
        }
        salida.extend_from_slice(&b);
        previo.copy_from_slice(bloque);
    }
    salida
}

/// AES-128-CBC, sin relleno: `datos` debe ser múltiplo de 16 bytes.
/// Solo la usa el Algoritmo 2.B (su entrada es (pw + K + udata) x64,
/// siempre múltiplo de 16 porque 64 lo es).
fn aes128_cbc_cifrar_sin_relleno(clave: &[u8], iv: &[u8], datos: &[u8]) -> Vec<u8> {
    let cifrador = Aes128::new_from_slice(clave).expect("clave AES-128 de 16 bytes");
    let mut salida = Vec::with_capacity(datos.len());
    let mut previo: [u8; 16] = iv.try_into().expect("IV de 16 bytes");
    for bloque in datos.chunks_exact(16) {
        let mut b = GenericArray::from_slice(bloque).to_owned();
        for i in 0..16 {
            b[i] ^= previo[i];
        }
        cifrador.encrypt_block(&mut b);
        previo.copy_from_slice(&b);
        salida.extend_from_slice(&b);
    }
    salida
}

/// AES-256-ECB, un bloque de 16 bytes: solo para /Perms.
fn aes256_ecb_descifrar_bloque(clave: &[u8], bloque: &[u8; 16]) -> [u8; 16] {
    let cifrador = Aes256::new_from_slice(clave).expect("clave AES-256 de 32 bytes");
    let mut b = GenericArray::from_slice(bloque).to_owned();
    cifrador.decrypt_block(&mut b);
    b.into()
}

/// Quita el relleno PKCS#7; `None` si el relleno no es válido.
fn quitar_relleno_pkcs7(datos: &[u8]) -> Option<Vec<u8>> {
    let n = *datos.last()? as usize;
    if n == 0 || n > 16 || n > datos.len() {
        return None;
    }
    if datos[datos.len() - n..].iter().any(|&b| b as usize != n) {
        return None;
    }
    Some(datos[..datos.len() - n].to_vec())
}

/// Descifra un string o stream cifrado con AES-256 (V=5): los 16
/// primeros bytes son el IV, el resto va en CBC con la clave de
/// archivo y se quita el relleno PKCS#7. `None` si los datos no
/// tienen forma de texto cifrado válido (demasiado cortos, longitud
/// no múltiplo de 16 o relleno inválido): el llamador deja el objeto
/// como está, igual que lopdf deja los objetos no descifrables.
fn descifrar_dato_aes(clave_archivo: &[u8], datos: &[u8]) -> Option<Vec<u8>> {
    if datos.len() < 32 || datos.len() % 16 != 0 {
        return None;
    }
    let mut iv = [0u8; 16];
    iv.copy_from_slice(&datos[..16]);
    let claro = aes256_cbc_descifrar_sin_relleno(clave_archivo, &iv, &datos[16..]);
    quitar_relleno_pkcs7(&claro)
}

/// Algoritmo 2.B (R=6) con la variante R=5 incluida: calcula el hash
/// de 32 bytes de una contraseña con una sal y un tercer sumando
/// (`udata`: vacío para la contraseña de usuario, la U de 48 bytes
/// para la de propietario). R=5 es un solo SHA-256; R=6 itera con
/// AES-128-CBC + SHA-256/384/512 según (suma de los 16 primeros bytes
/// de E) mod 3, hasta vuelta >= 64 y último byte de E <= vuelta - 32.
pub(crate) fn calcular_hash(
    revision: i64,
    contrasena: &[u8],
    sal: &[u8],
    udata: &[u8],
) -> Vec<u8> {
    let mut k: Vec<u8> = Sha256::digest([contrasena, sal, udata].concat()).to_vec();
    if revision < 6 {
        return k;
    }
    let mut vuelta: usize = 0;
    loop {
        vuelta += 1;
        let mut k1: Vec<u8> =
            Vec::with_capacity((contrasena.len() + k.len() + udata.len()) * 64);
        for _ in 0..64 {
            k1.extend_from_slice(contrasena);
            k1.extend_from_slice(&k);
            k1.extend_from_slice(udata);
        }
        let e = aes128_cbc_cifrar_sin_relleno(&k[..16], &k[16..32], &k1);
        let eleccion: usize = e[..16].iter().map(|&b| b as usize).sum::<usize>() % 3;
        k = match eleccion {
            0 => Sha256::digest(&e).to_vec(),
            1 => Sha384::digest(&e).to_vec(),
            _ => Sha512::digest(&e).to_vec(),
        };
        if vuelta >= 64 && (e[e.len() - 1] as usize) <= vuelta - 32 {
            break;
        }
    }
    k.truncate(32);
    k
}

/// Deriva la clave de archivo (32 bytes) desde el diccionario
/// Encrypt y una contraseña: prueba primero la de usuario (/U+/UE)
/// y, solo si `permitir_propietario`, luego la de propietario
/// (/O+/OE). `None` si ninguna valida. (v0.89, R137) Sin
/// contraseña indicada solo se prueba la vacía como usuario: con
/// propietario vacío y usuario con clave, probar la vacía como
/// propietario abría el documento sin pedir la clave de usuario.
pub(crate) fn derivar_clave_archivo(
    revision: i64,
    u: &[u8],
    ue: &[u8],
    o: &[u8],
    oe: &[u8],
    contrasena: &[u8],
    permitir_propietario: bool,
) -> Option<Vec<u8>> {
    let pw: &[u8] = &contrasena[..contrasena.len().min(127)];
    let iv_cero = [0u8; 16];
    // Contraseña de usuario.
    if u.len() >= 48 && ue.len() == 32 {
        let hash = calcular_hash(revision, pw, &u[32..40], &[]);
        if hash == u[..32] {
            let clave = calcular_hash(revision, pw, &u[40..48], &[]);
            return Some(aes256_cbc_descifrar_sin_relleno(
                &clave, &iv_cero, ue,
            ));
        }
    }
    // Contraseña de propietario: el tercer sumando es la U entera.
    if permitir_propietario && o.len() >= 48 && u.len() >= 48 && oe.len() == 32 {
        let hash = calcular_hash(revision, pw, &o[32..40], &u[..48]);
        if hash == o[..32] {
            let clave = calcular_hash(revision, pw, &o[40..48], &u[..48]);
            return Some(aes256_cbc_descifrar_sin_relleno(
                &clave, &iv_cero, oe,
            ));
        }
    }
    None
}

/// Lee una entrada de cadena del diccionario Encrypt como bytes.
fn cadena_encrypt(d: &lopdf::Dictionary, clave: &[u8]) -> Result<Vec<u8>, ErrorAes> {
    let nombre = match clave {
        b"U" => "/U",
        b"O" => "/O",
        b"UE" => "/UE",
        b"OE" => "/OE",
        b"Perms" => "/Perms",
        _ => "?",
    };
    let obj = d
        .get(clave)
        .map_err(|_| ErrorAes::EntradaFaltante(nombre))?;
    obj.as_str()
        .map(|s| s.to_vec())
        .map_err(|_| ErrorAes::TipoInvalido(nombre))
}

/// Descifra en el sitio todas las cadenas de un objeto y, si es un
/// stream, su contenido y su diccionario. lopdf solo descifra los
/// String/Stream de nivel superior; aquí se baja también a los
/// diccionarios y arrays anidados (p. ej. las cadenas de /Info, de
/// anotaciones o de /DA), porque en el archivo van cifradas igual que
/// las de nivel superior. Cada cadena se toca una sola vez: el
/// recorrido es único y no se vuelve a descifrar nada ya descifrado.
fn descifrar_objeto_recursivo(obj: &mut Object, clave_archivo: &[u8]) {
    match obj {
        Object::String(contenido, _) => {
            if let Some(claro) = descifrar_dato_aes(clave_archivo, contenido) {
                *contenido = claro;
            }
        }
        Object::Stream(stream) => {
            if let Some(claro) = descifrar_dato_aes(clave_archivo, &stream.content) {
                stream.set_content(claro);
            }
            for (_, valor) in stream.dict.iter_mut() {
                descifrar_objeto_recursivo(valor, clave_archivo);
            }
        }
        Object::Dictionary(d) => {
            for (_, valor) in d.iter_mut() {
                descifrar_objeto_recursivo(valor, clave_archivo);
            }
        }
        Object::Array(arr) => {
            for el in arr.iter_mut() {
                descifrar_objeto_recursivo(el, clave_archivo);
            }
        }
        _ => {}
    }
}
/// Descifra el documento con AES-256 (V=5, R=5/6) usando la
/// contraseña dada (como usuario y, solo si `permitir_propietario`,
/// también como propietario; ver R137 en pdf_entrada_cifrado.rs).
/// Recorrido como `Document::decrypt` de lopdf: salta el diccionario
/// Encrypt y el stream Metadata si `EncryptMetadata` es falso,
/// descifra los String/Stream (también los anidados en diccionarios y
/// arrays, que lopdf deja cifrados) y quita /Encrypt del trailer. Devuelve P (de /Perms) si se pudo leer, o `None`.
/// Errores: contraseña incorrecta, diccionario incompleto o V/R no
/// cubiertos. Un objeto con relleno inválido se deja como está (no
/// tumba la apertura: la contraseña ya se validó con /U o /O).
pub(crate) fn descifrar_documento_aes(
    doc: &mut Document,
    password: &str,
    permitir_propietario: bool,
) -> Result<Option<i32>, ErrorAes> {
    let id_encrypt = doc
        .trailer
        .get(b"Encrypt")
        .and_then(Object::as_reference)
        .map_err(|_| ErrorAes::SinDiccionarioEncrypt)?;
    // Se clonan los valores que hacen falta antes del recorrido
    // mutable (el diccionario vive dentro de `doc.objects`).
    let (revision, u, ue, o, oe, perms_crudo, metadata_cifrada) = {
        let d = doc.get_encrypted().map_err(|_| ErrorAes::SinDiccionarioEncrypt)?;
        let revision = d
            .get(b"R")
            .and_then(|v| v.as_i64())
            .map_err(|_| ErrorAes::EntradaFaltante("/R"))?;
        if !(5..=6).contains(&revision) {
            return Err(ErrorAes::NoSoportado("/R fuera de 5..=6"));
        }
        let v = d
            .get(b"V")
            .and_then(|v| v.as_i64())
            .map_err(|_| ErrorAes::EntradaFaltante("/V"))?;
        if v != 5 {
            return Err(ErrorAes::NoSoportado("/V distinto de 5"));
        }
        if let Some(f) = d.get(b"Filter").ok().and_then(|v| v.as_name().ok()) {
            if f != b"Standard" {
                // Cifrado por certificado (/Adobe.PubSec) o de otro
                // manejador: no es contraseña estándar.
                return Err(ErrorAes::NoSoportado("/Filter distinto de /Standard"));
            }
        }
        let u = cadena_encrypt(d, b"U")?;
        let ue = cadena_encrypt(d, b"UE")?;
        let o = cadena_encrypt(d, b"O")?;
        let oe = cadena_encrypt(d, b"OE")?;
        let perms_crudo = cadena_encrypt(d, b"Perms").ok();
        let metadata_cifrada = d
            .get(b"EncryptMetadata")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        (revision, u, ue, o, oe, perms_crudo, metadata_cifrada)
    };
    let clave_archivo = derivar_clave_archivo(
        revision,
        &u,
        &ue,
        &o,
        &oe,
        password.as_bytes(),
        permitir_propietario,
    )
    .ok_or(ErrorAes::ContrasenaIncorrecta)?;
    for (&id, obj) in doc.objects.iter_mut() {
        // El diccionario Encrypt no va cifrado.
        if id == id_encrypt {
            continue;
        }
        // Metadata sin cifrar: se deja como está.
        if obj.type_name().unwrap_or("") == "Metadata" && !metadata_cifrada {
            continue;
        }
        descifrar_objeto_recursivo(obj, &clave_archivo);
    }
    // /Perms: se descifra aparte (ECB) y se lee P; si no es válido
    // no tumba la apertura (se devuelve None).
    let permisos = match perms_crudo {
        Some(p) if p.len() == 16 => {
            let mut bloque = [0u8; 16];
            bloque.copy_from_slice(&p);
            let claro = aes256_ecb_descifrar_bloque(&clave_archivo, &bloque);
            if &claro[9..12] == b"adb" {
                Some(i32::from_le_bytes(claro[0..4].try_into().expect("4 bytes")))
            } else {
                None
            }
        }
        _ => None,
    };
    doc.trailer.remove(b"Encrypt");
    Ok(permisos)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_a_bytes(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn bytes_a_hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{:02x}", x)).collect()
    }

    // --- Vectores NIST: SHA-256/384/512 (FIPS 180-4) ---
    #[test]
    fn sha256_vectores_nist() {
        // "" y "abc" (FIPS 180-4 §B.1) y el mensaje de 56 bytes (§B.2).
        assert_eq!(
            bytes_a_hex(&Sha256::digest(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            bytes_a_hex(&Sha256::digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            bytes_a_hex(&Sha256::digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn sha384_512_vectores_nist() {
        assert_eq!(
            bytes_a_hex(&Sha384::digest(b"abc")),
            "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7"
        );
        assert_eq!(
            bytes_a_hex(&Sha512::digest(b"abc")),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
        assert_eq!(
            bytes_a_hex(&Sha512::digest(b"")),
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
        );
    }

    // --- Vectores NIST SP 800-38A: AES-CBC (F.2.1 y F.2.5) ---
    // Texto claro de 4 bloques (F.2) y clave/IV de la publicación.
    // El bloque 1 de cada cifra coincide con el valor publicado; los
    // bloques 2-4 se comprobaron además con openssl 3.0.13.
    const NIST_CLAVE_256: &str =
        "603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4";
    const NIST_CLAVE_128: &str = "2b7e151628aed2a6abf7158809cf4f3c";
    const NIST_IV: &str = "000102030405060708090a0b0c0d0e0f";
    const NIST_PLANO: &str = "6bc1bee22e409f96e93d7e117393172a\
        ae2d8a571e03ac9c9eb76fac45af8e51\
        30c81c46a35ce411e5fbc1191a0a52ef\
        f69f2445df4f9b17ad2b417be66c3710";
    const NIST_CIFRADO_256: &str = "f58c4c04d6e5f1ba779eabfb5f7bfbd\
        69cfc4e967edb808d679f777bc6702c7d\
        39f23369a9d9bacfa530e26304231461b\
        2eb05e2c39be9fcda6c19078c6a9d1b";
    const NIST_CIFRADO_128: &str = "7649abac8119b246cee98e9b12e9197d\
        5086cb9b507219ee95db113a917678b27\
        3bed6b8e3c1743b7116e69e222295163ff\
        1caa1681fac09120eca307586e1a7";

    #[test]
    fn aes256_cbc_vectores_nist_f25() {
        let clave = hex_a_bytes(NIST_CLAVE_256);
        let iv: [u8; 16] = hex_a_bytes(NIST_IV).try_into().unwrap();
        let plano = hex_a_bytes(NIST_PLANO);
        let cifrado = hex_a_bytes(NIST_CIFRADO_256);
        assert_eq!(
            aes256_cbc_descifrar_sin_relleno(&clave, &iv, &cifrado),
            plano
        );
    }

    #[test]
    fn aes128_cbc_vectores_nist_f21() {
        // F.2.1 AES-128-CBC: el cifrado (el 2.B lo usa para cifrar).
        let clave = hex_a_bytes(NIST_CLAVE_128);
        let iv = hex_a_bytes(NIST_IV);
        let plano = hex_a_bytes(NIST_PLANO);
        let cifrado = hex_a_bytes(NIST_CIFRADO_128);
        assert_eq!(
            aes128_cbc_cifrar_sin_relleno(&clave, &iv, &plano),
            cifrado
        );
    }

    // --- Algoritmo 2.A/2.B contra un fixture qpdf (R=6) ---
    // Clave de archivo esperada: calculada de forma independiente en
    // Python (hashlib + pypdf 7.2.0, `AlgV5.verify_user_password`) a
    // partir del diccionario /Encrypt del fixture. Si la derivación
    // nuestra coincide, el 2.B y el 2.A son correctos.
    #[test]
    fn alg2b_clave_archivo_fixture_r6() {
        let bytes = include_bytes!("../prueba/fixtures-aes256/aes256-usuario-propietario.pdf");
        let doc = Document::load_mem(bytes).expect("carga del fixture R=6");
        let d = doc.get_encrypted().expect("diccionario /Encrypt");
        let u = d.get(b"U").unwrap().as_str().unwrap().to_vec();
        let ue = d.get(b"UE").unwrap().as_str().unwrap().to_vec();
        let o = d.get(b"O").unwrap().as_str().unwrap().to_vec();
        let oe = d.get(b"OE").unwrap().as_str().unwrap().to_vec();
        let clave = derivar_clave_archivo(6, &u, &ue, &o, &oe, b"usuario44", true)
            .expect("la contraseña de usuario abre el fixture R=6");
        assert_eq!(bytes_a_hex(&clave), CLAVE_R6_ESPERADA);
        // La de propietario da la misma clave de archivo.
        let clave_o = derivar_clave_archivo(6, &u, &ue, &o, &oe, b"propietario44", true)
            .expect("la contraseña de propietario abre el fixture R=6");
        assert_eq!(clave_o, clave);
        // Contraseña incorrecta: ninguna valida.
        assert!(derivar_clave_archivo(6, &u, &ue, &o, &oe, b"incorrecta", true).is_none());
    }

    #[test]
    fn alg2a_clave_archivo_fixture_r5() {
        let bytes = include_bytes!("../prueba/fixtures-aes256/aes256-r5.pdf");
        let doc = Document::load_mem(bytes).expect("carga del fixture R=5");
        let d = doc.get_encrypted().expect("diccionario /Encrypt");
        let u = d.get(b"U").unwrap().as_str().unwrap().to_vec();
        let ue = d.get(b"UE").unwrap().as_str().unwrap().to_vec();
        let o = d.get(b"O").unwrap().as_str().unwrap().to_vec();
        let oe = d.get(b"OE").unwrap().as_str().unwrap().to_vec();
        let clave = derivar_clave_archivo(5, &u, &ue, &o, &oe, b"usuario44", true)
            .expect("la contraseña de usuario abre el fixture R=5");
        assert_eq!(bytes_a_hex(&clave), CLAVE_R5_ESPERADA);
        let clave_o = derivar_clave_archivo(5, &u, &ue, &o, &oe, b"propietario44", true)
            .expect("la contraseña de propietario abre el fixture R=5");
        assert_eq!(clave_o, clave);
    }

    // --- Conversión de punta a punta (fixtures qpdf) ---
    use crate::pdf_a_word::convertir_pdf_a_word_con_contrasena;
    use crate::registro_logs::CodigoError;

    /// Texto de `word/document.xml` sin etiquetas, para buscar el
    /// contenido convertido sin depender del reparto en runs.
    fn texto_docx(docx: &[u8]) -> String {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(docx.to_vec()))
            .expect("el .docx es un zip");
        let mut f = z.by_name("word/document.xml").expect("document.xml");
        let mut xml = String::new();
        use std::io::Read;
        f.read_to_string(&mut xml).expect("leer document.xml");
        let mut texto = String::with_capacity(xml.len());
        let mut dentro = false;
        for c in xml.chars() {
            match c {
                '<' => dentro = true,
                '>' => dentro = false,
                _ => {
                    if !dentro {
                        texto.push(c);
                    }
                }
            }
        }
        texto
    }

    fn media_docx(docx: &[u8]) -> usize {
        let z = zip::ZipArchive::new(std::io::Cursor::new(docx.to_vec()))
            .expect("el .docx es un zip");
        z.file_names()
            .filter(|n| n.starts_with("word/media/"))
            .count()
    }

    /// Contenido de `docProps/core.xml` (título/autor del Word).
    fn propiedades_docx(docx: &[u8]) -> String {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(docx.to_vec()))
            .expect("el .docx es un zip");
        let mut s = String::new();
        if let Ok(mut f) = z.by_name("docProps/core.xml") {
            use std::io::Read;
            let _ = f.read_to_string(&mut s);
        }
        s
    }

    /// El Word convertido trae el título, el texto y las celdas de
    /// la tabla, y la imagen del documento base.
    fn afirma_contenido_base(
        docx: &[u8],
        reporte: &crate::pdf_a_word::ReporteConversion,
        con_metadatos: bool,
    ) {
        assert!(reporte.cifrado);
        assert_eq!(reporte.paginas, 1);
        let texto = texto_docx(docx);
        assert!(
            texto.contains("Prueba AES-256 Nwish"),
            "falta el título en el Word: {}",
            &texto[..texto.len().min(300)]
        );
        assert!(texto.contains("Texto de prueba para el cifrado AES-256."));
        assert!(texto.contains("Celda A1"));
        assert!(texto.contains("Celda B2"));
        assert!(
            media_docx(docx) >= 1,
            "falta la imagen en el Word convertido"
        );
        // Las cadenas de /Info van cifradas igual que el resto: el
        // Word debe llevar el título y el autor legibles, no basura.
        // (Solo en el camino AES: lopdf deja las de RC4 cifradas,
        // comportamiento previo que no se toca en v0.44.)
        if con_metadatos {
            let props = propiedades_docx(docx);
            assert!(
                props.contains("Prueba AES-256 Nwish"),
                "el título de /Info no se descifró: {}",
                props
            );
            assert!(props.contains("Nwish"), "el autor de /Info no se descifró");
        }
    }

    #[test]
    fn conversion_aes256_r6_usuario_y_propietario() {
        let bytes = include_bytes!("../prueba/fixtures-aes256/aes256-usuario-propietario.pdf");
        let (docx, rep) = convertir_pdf_a_word_con_contrasena(bytes, Some("usuario44"))
            .expect("conversión con la contraseña de usuario");
        afirma_contenido_base(&docx, &rep, true);
        let (docx, rep) = convertir_pdf_a_word_con_contrasena(bytes, Some("propietario44"))
            .expect("conversión con la contraseña de propietario");
        afirma_contenido_base(&docx, &rep, true);
    }

    #[test]
    fn conversion_aes256_r5() {
        let bytes = include_bytes!("../prueba/fixtures-aes256/aes256-r5.pdf");
        let (docx, rep) = convertir_pdf_a_word_con_contrasena(bytes, Some("usuario44"))
            .expect("conversión R=5 con la contraseña de usuario");
        afirma_contenido_base(&docx, &rep, true);
    }

    #[test]
    fn conversion_aes256_solo_propietario() {
        // Usuario vacío: se abre sin dar contraseña (la vacía como
        // usuario es el documento sin contraseña por diseño).
        let bytes = include_bytes!("../prueba/fixtures-aes256/aes256-solo-propietario.pdf");
        let (docx, rep) = convertir_pdf_a_word_con_contrasena(bytes, None)
            .expect("conversión solo-propietario sin contraseña");
        afirma_contenido_base(&docx, &rep, true);
        // Y también con la de propietario.
        let (docx, rep) = convertir_pdf_a_word_con_contrasena(bytes, Some("propietario44"))
            .expect("conversión solo-propietario con la contraseña de propietario");
        afirma_contenido_base(&docx, &rep, true);
    }

    #[test]
    fn conversion_aes256_solo_usuario() {
        let bytes = include_bytes!("../prueba/fixtures-aes256/aes256-solo-usuario.pdf");
        let (docx, rep) = convertir_pdf_a_word_con_contrasena(bytes, Some("usuario44"))
            .expect("conversión solo-usuario");
        afirma_contenido_base(&docx, &rep, true);
    }

    #[test]
    fn conversion_rc4_sin_regresion() {
        for (nombre, bytes) in [
            (
                "rc4-128",
                include_bytes!("../prueba/fixtures-aes256/rc4-128.pdf").as_slice(),
            ),
            (
                "rc4-40",
                include_bytes!("../prueba/fixtures-aes256/rc4-40.pdf").as_slice(),
            ),
        ] {
            let (docx, rep) = convertir_pdf_a_word_con_contrasena(bytes, Some("usuario44"))
                .unwrap_or_else(|e| panic!("conversión {}: {}", nombre, e));
            // Sin comprobar metadatos: lopdf deja las cadenas de /Info
            // cifradas en el camino RC4 (comportamiento previo).
            afirma_contenido_base(&docx, &rep, false);
        }
    }

    /// (v0.89, R137) Sin clave válida la conversión es error E006,
    /// no un Word vacío: el error lleva el código y el mensaje
    /// distingue «hace falta la contraseña» de «la indicada no lo
    /// abrió».
    fn afirma_e006(
        resultado: Result<
            (Vec<u8>, crate::pdf_a_word::ReporteConversion),
            Box<dyn std::error::Error>,
        >,
        fragmento: &str,
    ) {
        let e = resultado.expect_err("sin clave válida no hay conversión");
        let en = e
            .downcast_ref::<crate::registro_logs::ErrorNwish>()
            .expect("el error es ErrorNwish");
        assert_eq!(en.codigo, CodigoError::CifradoSinContrasena);
        assert!(
            en.detalle.contains(fragmento),
            "detalle sin «{}»: {}",
            fragmento,
            en.detalle
        );
    }

    #[test]
    fn conversion_sin_contrasena_e006() {
        let bytes = include_bytes!("../prueba/fixtures-aes256/aes256-usuario-propietario.pdf");
        afirma_e006(
            convertir_pdf_a_word_con_contrasena(bytes, None),
            "hace falta la contraseña",
        );
    }

    #[test]
    fn conversion_contrasena_incorrecta_e006() {
        let bytes = include_bytes!("../prueba/fixtures-aes256/aes256-usuario-propietario.pdf");
        afirma_e006(
            convertir_pdf_a_word_con_contrasena(bytes, Some("incorrecta")),
            "la contraseña indicada con --password no lo abrió",
        );
    }

    #[test]
    fn conversion_solo_usuario_sin_clave_e006() {
        // Propietario vacío y usuario con clave: sin indicar clave
        // NO se abre (hasta v0.88 la vacía como propietario lo
        // abría solo).
        let bytes = include_bytes!("../prueba/fixtures-aes256/aes256-solo-usuario.pdf");
        afirma_e006(
            convertir_pdf_a_word_con_contrasena(bytes, None),
            "hace falta la contraseña",
        );
    }

    #[test]
    fn conversion_solo_propietario_clave_incorrecta_e006() {
        // Usuario vacío pero clave indicada incorrecta: solo se
        // prueba la indicada, no se cae a la vacía.
        let bytes = include_bytes!("../prueba/fixtures-aes256/aes256-solo-propietario.pdf");
        afirma_e006(
            convertir_pdf_a_word_con_contrasena(bytes, Some("incorrecta")),
            "la contraseña indicada con --password no lo abrió",
        );
    }

    #[test]
    fn conversion_rc4_propietario() {
        // (v0.89, R137) La clave de propietario RC4 abre en R=3 y
        // en R=2 (lopdf solo autentica la de usuario; la
        // recuperación de /O es propia).
        for (nombre, bytes) in [
            (
                "rc4-128",
                include_bytes!("../prueba/fixtures-aes256/rc4-128.pdf").as_slice(),
            ),
            (
                "rc4-40",
                include_bytes!("../prueba/fixtures-aes256/rc4-40.pdf").as_slice(),
            ),
        ] {
            let (docx, rep) = convertir_pdf_a_word_con_contrasena(bytes, Some("propietario44"))
                .unwrap_or_else(|e| panic!("conversión {} propietario: {}", nombre, e));
            afirma_contenido_base(&docx, &rep, false);
        }
    }

    #[test]
    fn conversion_rc4_clave_test_no_se_adivina() {
        // (v0.89, R137) Fixture con clave de usuario "test": hasta
        // v0.88 se abría sin pedirla (estaba entre las conocidas).
        // Sin clave: E006. Con la clave indicada: convierte.
        let bytes = include_bytes!("../prueba/fixtures-aes256/rc4-test.pdf");
        afirma_e006(
            convertir_pdf_a_word_con_contrasena(bytes, None),
            "hace falta la contraseña",
        );
        let (docx, rep) = convertir_pdf_a_word_con_contrasena(bytes, Some("test"))
            .expect("con la clave indicada sí convierte");
        assert!(rep.cifrado);
        assert!(texto_docx(&docx).contains("Clave test no debe adivinarse"));
    }

    #[test]
    fn archivo_e006_no_crea_ni_sobrescribe_destino() {
        // (v0.89, R137) En la ruta de archivo, el E006 llega antes
        // de escribir: un destino preexistente queda intacto y uno
        // nuevo no se crea.
        let dir = std::env::temp_dir().join(format!(
            "nwish-v089-e006-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("carpeta temporal");
        let entrada = dir.join("cifrado.pdf");
        std::fs::write(
            &entrada,
            include_bytes!("../prueba/fixtures-aes256/aes256-usuario-propietario.pdf"),
        )
        .expect("escribir fixture");
        let destino = dir.join("destino.docx");
        std::fs::write(&destino, b"DESTINO PREVIO").expect("destino previo");
        let e = crate::pdf_a_word::convertir_pdf_a_word_archivo_con_contrasena(
            &entrada,
            &destino,
            None,
        )
        .expect_err("sin clave no convierte");
        assert_eq!(
            e.downcast_ref::<crate::registro_logs::ErrorNwish>()
                .expect("ErrorNwish")
                .codigo,
            CodigoError::CifradoSinContrasena
        );
        assert_eq!(
            std::fs::read(&destino).expect("destino sigue ahí"),
            b"DESTINO PREVIO"
        );
        let destino_nuevo = dir.join("nuevo.docx");
        let _ = std::fs::remove_file(&destino_nuevo);
        let _ = crate::pdf_a_word::convertir_pdf_a_word_archivo_con_contrasena(
            &entrada,
            &destino_nuevo,
            Some("incorrecta"),
        )
        .expect_err("con clave incorrecta no convierte");
        assert!(!destino_nuevo.exists(), "no se creó el destino");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn conversion_base_sin_cifrar() {
        let bytes = include_bytes!("../prueba/fixtures-aes256/base.pdf");
        let (docx, rep) = convertir_pdf_a_word_con_contrasena(bytes, None)
            .expect("conversión del base sin cifrar");
        assert!(!rep.cifrado);
        let texto = texto_docx(&docx);
        assert!(texto.contains("Prueba AES-256 Nwish"));
        assert!(texto.contains("Celda A1"));
        assert!(media_docx(&docx) >= 1);
    }

    #[test]
    fn encrypt_metadata_falso_deja_el_xmp_en_claro() {
        // Con --cleartext-metadata el stream /Metadata va sin cifrar:
        // tras abrir, su contenido debe ser el XMP original, no
        // basura por haber intentado descifrarlo.
        let bytes =
            include_bytes!("../prueba/fixtures-aes256/aes256-cleartext-metadata.pdf");
        let mut doc = Document::load_mem(bytes).expect("carga del fixture");
        descifrar_documento_aes(&mut doc, "usuario44", true)
            .expect("apertura del fixture cleartext-metadata");
        let mut visto = false;
        for (_, obj) in doc.objects.iter() {
            if obj.type_name().unwrap_or("") == "Metadata" {
                if let lopdf::Object::Stream(stream) = obj {
                    visto = true;
                    assert!(
                        stream.content.starts_with(b"<?xpacket"),
                        "el XMP no quedó en claro: {:?}",
                        &stream.content[..stream.content.len().min(40)]
                    );
                }
            }
        }
        assert!(visto, "no se encontró el stream /Metadata");
        // Y la conversión de punta a punta trae el contenido.
        let (docx, rep) = convertir_pdf_a_word_con_contrasena(bytes, Some("usuario44"))
            .expect("conversión cleartext-metadata");
        afirma_contenido_base(&docx, &rep, true);
    }

    #[test]
    fn perms_se_leen_del_fixture_r6() {
        // /Perms se descifra (AES-256-ECB) y se lee P; qpdf escribió
        // P=-4 (todos los permisos) en los fixtures.
        let bytes = include_bytes!("../prueba/fixtures-aes256/aes256-usuario-propietario.pdf");
        let mut doc = Document::load_mem(bytes).expect("carga del fixture R=6");
        let permisos = descifrar_documento_aes(&mut doc, "usuario44", true)
            .expect("apertura del fixture R=6");
        assert_eq!(permisos, Some(-4));
        // Y el trailer ya no trae /Encrypt.
        assert!(doc.trailer.get(b"Encrypt").is_err());
    }

    // Claves de archivo esperadas (hex), calculadas en Python con
    // pypdf 7.2.0 (implementación independiente) desde los fixtures.
    // Se rellenan al generar los fixtures; ver
    // prueba/fixtures-aes256/claves_esperadas.txt.
    const CLAVE_R6_ESPERADA: &str = include_str!("../prueba/fixtures-aes256/claves_esperadas_r6.txt");
    const CLAVE_R5_ESPERADA: &str = include_str!("../prueba/fixtures-aes256/claves_esperadas_r5.txt");
}
