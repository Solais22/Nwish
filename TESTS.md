# TESTS.md — Resultados de pruebas, v0.50 (anonimizados)

Análisis de pruebas de Nwish **v0.50.0** (2026-12-06), variante pública
(sin Nwish OCR: el OCR es una pieza privada aparte y no forma parte de
este repositorio). Los documentos de control se nombran con etiquetas
genéricas; ningún documento de prueba se nombra en este archivo ni en
los nombres de archivo del árbol.

## Suite unitaria

```sh
cargo test --release
```

**534 pruebas de biblioteca + 11 del binario, 0 fallos**, medido en el
árbol público (variante sin OCR). Las cifras de palabras son el conteo del motor; el `.docx`
generado puede contar distinto porque Word une corridas sin separador
al contar.

Los tests que necesitan un documento concreto leen la variable
`NWISH_PDF_PRUEBA` (ver `src/lib.rs`); sin ella, esos tests no se ejecutan
contra un documento y la suite corre con los tests que no lo necesitan.

Los fixtures de cifrado AES-256/RC4 van incrustados como arrays de bytes
en `src/fixtures_aes256.rs` (sintéticos, generados con qpdf) y sus tests
corren en un clon fresco. Los 8 tests de color CMYK leen sus JPEG de
`prueba/fixtures-cmyk/` y se saltan si no están (esas imágenes se
extrajeron de un documento de prueba y no forman parte del repositorio).

## Corpus de regresión

| Corpus | Limpio | Avisos | Falla |
|---|---|---|---|
| Muestra de 310 PDFs | 92 | 150 | 68 |
| Colección pequeña de 41 PDFs | 15 | 26 | 0 |

La variante pública v0.50 no se volvió a medir sobre el corpus: en PDFs
con capa de texto se comporta como la v0.49 (mismo código, sin OCR);
las páginas escaneadas salen como imagen, sin texto editable. Sin
cambios de clase entre v0.48 y v0.49. La puerta que manda es que
ninguna corrección mejore un documento y empeore otro: cada arreglo se
mide en los 4 documentos de control y se rechaza si regresa alguno.

## Documentos de control (v0.50, variante pública)

| Documento | Palabras | Tablas | Imágenes | Páginas (LibreOffice) |
|---|---|---|---|---|
| Libro de prueba A (230 pp) | 57.139 / 57.522 = **99,33 %** | **31** | 291 / 291 | 263 |
| Registro de prueba (740 pp) | 155.433 / 155.433 = **100 %** | **741** | 3 / 3 | **740 exactas** |
| Boleta de prueba (12 pp) | 2.148 (motor) / 2.268 (docx) | **36** | 33 / 33 | 18 |
| Documento de prueba D | 671 / 694 | 0 | 14 / 14 | 23 |

- **Libro de prueba A**: VERA compara 1.445 elementos sin
  desincronización. Modo fiel y modo limpio (`--modo fiel|limpio`).
  La página escaneada de la contraportada sale como imagen (sin OCR
  en la variante pública).
- **Registro de prueba**: la puerta es 740 páginas exactas en LibreOffice;
  la firma de cierre quedó en dos bloques laterales.
- **Boleta de prueba**: visual 98,6 % a ojo (título completo, sin banda
  amarilla, sin rectángulo vacío sobre las observaciones).
- **Puerta de tablas**: **31 tablas reales**. La puerta anterior («40
  tablas») se retiró porque contaba 9 tablas falsas (prosa detectada
  como tabla).

## Cifrado

PDF protegidos con **AES-256** (revisiones 5 y 6) y RC4 se abren con la
contraseña. Sin contraseña, o con una incorrecta, la conversión se niega
con el error **E006** y el código de salida no es 0.

## Límites conocidos (v0.50, variante pública)

- Las páginas escaneadas sin capa de texto salen como imagen, sin
  texto editable: la variante pública no incluye Nwish OCR (pieza
  privada aparte).
- La comparación VERA usa la geometría declarada, no dónde dibuja Word
  en la pantalla; la prueba decisiva sigue siendo abrir el `.docx` en
  Microsoft Word real.
- El color de un panel de la contraportada sale #C9CCCE en vez del gris
  #D8D7D7 medido: el color pasa por un perfil ICC que el motor convierte
  sin aplicar el perfil. Un motor ICC real es una decisión de capacidad,
  no un arreglo de esta versión.
- El pie de una figura (23.3) sigue cortado por la foto anclada encima.
