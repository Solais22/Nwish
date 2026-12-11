# TESTS.md — Resultados de pruebas, v0.61 (anonimizados)

Análisis de pruebas de Nwish **v0.61.0** (2026-12-10), variante pública
(sin Nwish OCR: el OCR es una pieza privada aparte y no forma parte de
este repositorio). Los documentos de control se nombran con etiquetas
genéricas; ningún documento de prueba se nombra en este archivo ni en
los nombres de archivo del árbol.

## Suite unitaria

```sh
cargo test --release
```

**678 pruebas de biblioteca + 11 + 2 + 11 del binario, 0 fallos**, medido en el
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
| Muestra de 310 PDFs | 92 | 149 | 69 |
| Colección pequeña de 41 PDFs | 16 | 25 | 0 |

La variante pública v0.61 no se volvió a medir sobre el corpus: en PDFs
con capa de texto se comporta como la variante con OCR (mismo código,
sin OCR); las páginas escaneadas salen como imagen, sin texto editable.
Dos archivos cambian de clase entre v0.60 y v0.61 (medido en la variante con OCR:
92/147/71 → 92/149/69 y 16/25/0; dos archivos pasan de FALLA a AVISOS por
tiempo de pared: uno cruza el tope de 60 s solo cuando la máquina está
cargada (aislado tarda 46,6 s) y el otro deja de agotar el tope; verificado
no regresión en ambos casos).
La puerta que manda es que
ninguna corrección mejore un documento y empeore otro: cada arreglo se
mide en los 4 documentos de control y se rechaza si regresa alguno.

## Documentos de control (v0.61, variante pública)

| Documento | Palabras | Tablas | Imágenes | Páginas (LibreOffice) |
|---|---|---|---|---|
| Libro de prueba A (230 pp) | 57.139 / 57.522 = **99,33 %** | **33** | 291 / 291 | 255 |
| Registro de prueba (740 pp) | 155.433 / 155.433 = **100 %** | **741** | 3 / 3 | **740 exactas** |
| Boleta de prueba (12 pp) | 2.150 / 1.992 (motor), 2.112 (docx) | **36** | 33 / 33 | 15 |
| Documento de prueba D | 678 / 698 | 0 | 14 / 14 | 22 |

- **Libro de prueba A**: VERA compara 1.426 elementos sin
  desincronización (eran 1.444 en la v0.58: la R6 funde el párrafo
  partido y la R6b mide el después hasta la imagen). Modo fiel y modo limpio (`--modo fiel|limpio`).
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

- **Nuevo en la v0.61**: las viñetas con el marcador 0x7F ya son
  ítems de lista (en el documento de oficio, numPr 7 → 11); los
  caminos cerrados con esquinas redondeadas son rectángulos (21
  paneles nativos en el documento de Chromium); el texto que cae
  dentro de un panel anclado entra en la forma (el panel NUEVO ya no
  recorta su texto; la banda de encabezado duplicada desaparece); la
  guarda de frontera de tabla deja el título y el cierre fuera de la
  tabla (el documento de oficio «Pares de apriete» pasa de 7 a 6
  filas) y el encabezado de la Tabla 1 del documento de referencia
  vuelve dentro de la tabla (12 filas); los encabezados numerados
  («2.2. …») salen en párrafo propio con Heading y el número como
  texto literal (8 encabezados numerados; numPr 62 → 58); las
  referencias [1]–[55] ya no son tablas: son 55 párrafos con
  sangría francesa (estilo Referencia); los checkmarks sin ToUnicode
  de la fuente bbding salen como ✔ (41 en la Tabla 1, antes `"`); las
  sangrías imposibles se corrigen (el párrafo «Page Diversity» pierde
  su w:right=4950, mayor que la columna; los párrafos con esa
  sangría pasan de 17 a 5); VERA compara contención (texto dentro de
  su forma, fondo sin duplicar, dos columnas) con 0 desviaciones en
  los documentos de control; y vera-ojos renderiza con WordCraft en
  vez de LibreOffice. El demo cambia respecto a la v0.60
  (document.xml distinto): R21 quita una sangría derecha imposible
  (w:right=4803) de un párrafo que se centraba falsamente en la
  mitad de la página. VERA compara 28 elementos con 0 desviaciones
  de hueco en el ejemplo; Chromium 91 pares / 5 desviaciones; Libro A
  83 / 32 en privado y 84 / 33 en público, sin cambio. En la v0.58
  VERA empezó a medir los huecos verticales (tolerancia 8 pt) y el
  motor corrigió cinco reglas de espaciado (R1–R5).

## Cifrado

PDF protegidos con **AES-256** (revisiones 5 y 6) y RC4 se abren con la
contraseña. Sin contraseña, o con una incorrecta, la conversión se niega
con el error **E006** y el código de salida no es 0.

## Límites conocidos (v0.61, variante pública)

- Las páginas escaneadas sin capa de texto salen como imagen, sin
  texto editable: la variante pública no incluye Nwish OCR (pieza
  privada aparte).
- En PDFs de Chromium/Skia con texto glifo por glifo, la v0.61 deja
  fluir el texto sin salto forzado por página y emite el espacio
  después solo cuando el paso de línea no lo lleva ya; el Word de ese
  PDF queda en 16 páginas en vez de ~14 (eran 15 en la v0.57, 18 en la
  v0.56 y 25 en la v0.55): la que queda es la cola de las tablas largas
  y las imágenes que se derraman más en Word que en el PDF, más los
  huecos reales que ahora se miden (residual para la siguiente
  iteración). La correspondencia «una página del PDF = una página de
  Word» del modo fiel se relaja por diseño y se mide: en la v0.57 se
  probó forzarla con un salto por deriva y se revirtió tras medirlo,
  porque el modelo de flujo subestima el Word real; en la v0.59 se
  recalibró el modelo con el binario v0.58 y el salto por deriva no
  cierra (títulos a −1 y pies a +0 a la vez), así que no se implementa.
- En el documento de ejemplo, las formas nativas salen centradas y el
  cuadro de texto ya no se solapa con el párrafo (v0.53); las formas
  que abren una página salen en línea y se ven (v0.59) y las dos fotos
  quedan en la p. 2 del convertido junto con las formas (v0.59); el
  convertido pagina en 4 páginas frente a 3 del original (eran 5 hasta
  la v0.54). En la v0.61 el demo cambia respecto a la v0.60 (R21 quita
  una sangría derecha imposible de un párrafo). La similitud visual que reporta el motor baja a 63,3%
  (era 99,2%) porque su modelo de página va por saltos explícitos y el
  convertido ya casi no lleva — el render trae las 733 palabras.
- Las fotos que van fuera de las celdas de una tabla siguen sin
  colocarse dentro de ella; un segundo párrafo dentro de un cuadro de
  texto puede salir con estilo de título.
- El pie de una figura (23.3) sigue cortado por la foto anclada encima.
- La comparación VERA usa la geometría declarada, no dónde dibuja Word
  en la pantalla; la prueba decisiva sigue siendo abrir el `.docx` en
  Microsoft Word real. Desde la v0.61 VERA compara además contención
  (texto dentro de su forma, fondo sin duplicar, dos columnas): 0
  desviaciones en los documentos de control; en el documento de
  referencia quedan 52 (etiquetas de figuras vectoriales, rótulos de
  barras y artefactos del apéndice) como límites declarados.
- El color de un panel de la contraportada sale #C9CCCE en vez del gris
  #D8D7D7 medido: el color pasa por un perfil ICC que el motor convierte
  sin aplicar el perfil. Un motor ICC real es una decisión de capacidad,
  no un arreglo de esta versión.
- Las etiquetas de las figuras vectoriales agrupadas (sin un rectángulo
  que las encierre) quedan como párrafos sueltos junto a su figura:
  agrupar el vector y anclar cada etiqueta queda fuera del alcance de
  esta versión (límite declarado R14a).
- Un encabezado numerado en la misma línea que su párrafo («4. …» con
  el cuerpo en el mismo renglón) sigue fundido con él: partir una línea
  de tamaño mixto queda para una regla futura.
- La caja de texto canónica sigue pendiente de confirmación en Word
  real (teléfono): su causa en Word no está establecida de primera mano.
- La regla horizontal del encabezado sale como líneas sueltas en el
  cuerpo en vez de vivir en el encabezado: las páginas 2+ quedan sin
  regla bajo el encabezado.
