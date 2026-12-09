# TESTS.md — Resultados de pruebas, v0.58 (anonimizados)

Análisis de pruebas de Nwish **v0.58.0** (2026-12-09), variante pública
(sin Nwish OCR: el OCR es una pieza privada aparte y no forma parte de
este repositorio). Los documentos de control se nombran con etiquetas
genéricas; ningún documento de prueba se nombra en este archivo ni en
los nombres de archivo del árbol.

## Suite unitaria

```sh
cargo test --release
```

**623 pruebas de biblioteca + 11 del binario, 0 fallos**, medido en el
árbol público (variante sin OCR y sin la aplicación móvil). Las cifras de palabras
son el conteo del motor; el `.docx` generado puede contar distinto
porque Word une corridas sin separador al contar.

Los tests que necesitan un documento concreto leen la variable
`NWISH_PDF_PRUEBA` (ver `src/lib.rs`); sin ella, esos tests no se ejecutan
contra un documento y la suite corre con los tests que no lo necesitan.

Los fixtures de cifrado AES-256/RC4 se leen de `prueba/fixtures-aes256/`
(PDF sintéticos generados con qpdf) mediante `include_bytes!` en tiempo
de compilación de las pruebas: sin esos PDF, `cargo test` no compila;
`cargo build` sí. Los PDF no forman parte del repositorio (el push no
admite binarios); se generan con `prueba/fixtures-aes256/generar_fixtures.sh`,
y el zip público sí los trae. Los 8 tests de color CMYK leen sus JPEG de
`prueba/fixtures-cmyk/` también con `include_bytes!`: sin esas imágenes,
`cargo test` tampoco compila (esas imágenes se extrajeron de un
documento de prueba y no forman parte del repositorio).

## Corpus de regresión

| Corpus | Limpio | Avisos | Falla |
|---|---|---|---|
| Muestra de 310 PDFs | 92 | 146 | 72 |
| Colección pequeña de 41 PDFs | 16 | 25 | 0 |

La variante pública v0.58 no se volvió a medir sobre el corpus: en PDFs
con capa de texto se comporta como la variante con OCR (mismo código,
sin OCR); las páginas escaneadas salen como imagen, sin texto editable.
Dos cambios de clase entre v0.57 y v0.58 (medido en la variante con OCR:
92/146/72 y 16/25/0; los dos son por tiempo agotado de pared de 60 s en
archivos que convierten solos con la máquina tranquila, no una regresión
del código).
La puerta que manda es que
ninguna corrección mejore un documento y empeore otro: cada arreglo se
mide en los 4 documentos de control y se rechaza si regresa alguno.

## Documentos de control (v0.58, variante pública)

| Documento | Palabras | Tablas | Imágenes | Páginas (LibreOffice) |
|---|---|---|---|---|
| Libro de prueba A (230 pp) | 57.139 / 57.522 = **99,33 %** | **33** | 291 / 291 | 256 |
| Registro de prueba (740 pp) | 155.433 / 155.433 = **100 %** | **741** | 3 / 3 | **740 exactas** |
| Boleta de prueba (12 pp) | 2.150 / 1.992 (motor), 2.112 (docx) | **36** | 33 / 33 | 15 |
| Documento de prueba D | 678 / 698 | 0 | 14 / 14 | 22 |

- **Libro de prueba A**: VERA compara 1.444 elementos sin
  desincronización. Modo fiel y modo limpio (`--modo fiel|limpio`).
  La página escaneada de la contraportada sale como imagen (sin OCR
  en la variante pública).
- **Registro de prueba**: la puerta es 740 páginas exactas en LibreOffice;
  la firma de cierre quedó en dos bloques laterales.
- **Boleta de prueba**: comparación por contenido 94,83 % (igual que en
  la v0.55); el encabezado y el pie repetidos ahora viven en sus partes
  header/footer y se cuentan una sola vez (el conteo del docx baja de
  2.268 a 2.112 palabras sin perder contenido); LO 15 pp como en la v0.55.
- **Puerta de tablas**: **33 tablas reales**. La puerta anterior («40
  tablas») se retiró porque contaba 9 tablas falsas (prosa detectada
  como tabla). En la v0.51 la puerta subió de 31 a 33: las 2 nuevas son
  reales (dos grupos de figuras del libro de prueba A, verificadas en
  el PDF original: antes salían como texto y ahora salen como tabla).

- **Nuevo en la v0.58**: VERA ya mide los huecos verticales entre
  elementos consecutivos comparando el DOCX con el PDF (tolerancia 8 pt),
  y el motor corrige lo que esa medición encontró con cinco reglas
  generales: el hueco para el espacio-después se mide hasta la parte
  superior de la imagen (el hueco del diagrama del ejemplo baja de 39 pt
  a 9 pt, 8 reales); el hueco antes de una imagen se cuenta una sola vez;
  el hueco entre dos imágenes en línea se mide; el hueco entre dos
  párrafos se cuenta una sola vez (el después descuenta el antes del
  encabezado siguiente); y un dibujo rasterizado o una forma nativa en
  línea es imagen en línea y también lleva antes medido. El Chromium
  pasa de 53 a 7 desviaciones de hueco (de 90 pares medidos).

## Cifrado

PDF protegidos con **AES-256** (revisiones 5 y 6) y RC4 se abren con la
contraseña. Sin contraseña, o con una incorrecta, la conversión se niega
con el error **E006** y el código de salida no es 0.

## Límites conocidos (v0.58, variante pública)

- Las páginas escaneadas sin capa de texto salen como imagen, sin
  texto editable: la variante pública no incluye Nwish OCR (pieza
  privada aparte).
- En PDFs de Chromium/Skia con texto glifo por glifo, la v0.58 deja
  fluir el texto sin salto forzado por página y emite el espacio
  después solo cuando el paso de línea no lo lleva ya; el Word de ese
  PDF queda en 16 páginas en vez de ~14 (eran 15 en la v0.57, 18 en la
  v0.56 y 25 en la v0.55): la que queda es la cola de las tablas largas
  y las imágenes que se derraman más en Word que en el PDF, más los
  huecos reales que ahora se miden (residual para la siguiente
  iteración). La correspondencia «una página del PDF = una página de
  Word» del modo fiel se relaja por diseño y se mide: en la v0.57 se
  probó forzarla con un salto por deriva y se revirtió tras medirlo,
  porque el modelo de flujo subestima el Word real; calibrarlo con el
  binario v0.58 es el trabajo que falta.
- En el documento de ejemplo, las formas nativas salen centradas y el
  cuadro de texto ya no se solapa con el párrafo (v0.53); las formas
  quedan en la misma página que su encabezado y los dos párrafos
  laterales quedan con sus fotos en la p. 3 del convertido (v0.55); el
  convertido pagina en 4 páginas frente a 3 del original (eran 5 hasta
  la v0.54). La similitud visual que reporta el motor baja a 63,3%
  (era 99,2%) porque su modelo de página va por saltos explícitos y el
  convertido ya casi no lleva — el render trae las 738 palabras.
- Las fotos que van fuera de las celdas de una tabla siguen sin
  colocarse dentro de ella; un segundo párrafo dentro de un cuadro de
  texto puede salir con estilo de título.
- El pie de una figura (23.3) sigue cortado por la foto anclada encima.
- La comparación VERA usa la geometría declarada, no dónde dibuja Word
  en la pantalla; la prueba decisiva sigue siendo abrir el `.docx` en
  Microsoft Word real.
- El color de un panel de la contraportada sale #C9CCCE en vez del gris
  #D8D7D7 medido: el color pasa por un perfil ICC que el motor convierte
  sin aplicar el perfil. Un motor ICC real es una decisión de capacidad,
  no un arreglo de esta versión.
