# TESTS.md — Resultados de pruebas, v0.60 (anonimizados)

Análisis de pruebas de Nwish **v0.60.0** (2026-12-09), variante pública
(sin Nwish OCR: el OCR es una pieza privada aparte y no forma parte de
este repositorio). Los documentos de control se nombran con etiquetas
genéricas; ningún documento de prueba se nombra en este archivo ni en
los nombres de archivo del árbol.

## Suite unitaria

```sh
cargo test --release
```

**648 pruebas de biblioteca + 11 del binario, 0 fallos**, medido en el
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
| Muestra de 310 PDFs | 92 | 147 | 71 |
| Colección pequeña de 41 PDFs | 16 | 25 | 0 |

La variante pública v0.60 no se volvió a medir sobre el corpus: en PDFs
con capa de texto se comporta como la variante con OCR (mismo código,
sin OCR); las páginas escaneadas salen como imagen, sin texto editable.
Un cambio de clase entre v0.59 y v0.60 (medido en la variante con OCR:
92/147/71 y 16/25/0; un archivo pasa de AVISOS a FALLA por tiempo
agotado de pared de 60 s, verificado no regresión: aislado, v0.60 tarda
1m42,9 s de pared / 48,7 s de CPU y v0.59 tarda 1m43,8 s / 48,7 s).
La puerta que manda es que
ninguna corrección mejore un documento y empeore otro: cada arreglo se
mide en los 4 documentos de control y se rechaza si regresa alguno.

## Documentos de control (v0.60, variante pública)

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

- **Nuevo en la v0.60**: los títulos sueltos ya no se funden con el
  párrafo siguiente (un ítem de lista de una línea, todo en negrita, de
  hasta 10 palabras y al menos 1,5 pt mayor que el cuerpo sale en
  párrafo propio con Heading2; en el Chromium, H2 17 → 20); los paneles
  cortos con borde son fondo y se anclan detrás del texto (en el
  padrón, las 740 barras grises de fila pasan de en línea a ancladas
  detrás sin cambiar ni una página); el texto que cae dentro de una
  forma entra en la forma como txBox (elipse con sus dos textos
  dentro); y las listas multinivel son reales y renumeran desde su
  primer valor («3.», «3.1.», «3.2.», «4.», «4.1.», «5.»; la forma sin
  punto final queda como texto normal porque es indistinguible de un
  decimal). El demo sale idéntico al de la v0.59 (mismo document.xml).
  VERA compara 28 elementos con 0 desviaciones de hueco en el ejemplo;
  Chromium 91 pares / 5 desviaciones (eran 89 / 5: 2 pares más porque
  los títulos ya son párrafos propios); Libro A 83 / 32 en privado y
  84 / 33 en público, sin cambio. En la v0.58 VERA empezó a medir los
  huecos verticales (tolerancia 8 pt) y el motor corrigió cinco reglas
  de espaciado (R1–R5).

## Cifrado

PDF protegidos con **AES-256** (revisiones 5 y 6) y RC4 se abren con la
contraseña. Sin contraseña, o con una incorrecta, la conversión se niega
con el error **E006** y el código de salida no es 0.

## Límites conocidos (v0.60, variante pública)

- Las páginas escaneadas sin capa de texto salen como imagen, sin
  texto editable: la variante pública no incluye Nwish OCR (pieza
  privada aparte).
- En PDFs de Chromium/Skia con texto glifo por glifo, la v0.60 deja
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
  la v0.54). En la v0.60 el demo es idéntico al de la v0.59 (mismo
  document.xml). La similitud visual que reporta el motor baja a 63,3%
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
