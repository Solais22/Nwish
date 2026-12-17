# Nwish — motor offline de conversión PDF ⇄ Word, en Rust

Nwish convierte PDF a Word (`.docx`) y Word (`.docx`) a PDF **sin internet,
sin servidor y sin ningún SDK rentado**. Todo el código —lectura de PDF y
de `.docx`, reconstrucción de líneas, párrafos, columnas y tablas, diseño
y paginación, escritura de PDF y de `.docx`— está escrito en Rust en este
repositorio, con reglas propias medidas documento a documento.

**Estado:** la release publicada más reciente es la **v0.97.0** (ver
[Releases](../../releases)): cierra los diez puntos de una auditoría
externa de la v0.86, corregidos versión a versión (v0.87–v0.97) —
artefactos con clase y conteo, contraste re-comprobado tras quitar
fondos, cifrado sin adivinar claves (E006 real), glifo entrelazado y
bidi, denominador independiente del verificador, tablas con bordes
medidos, justificado por bordes alineados, radio/girado/huecos,
higiene y cota de memoria, corpus de regresión y refactor de las
funciones gigantes sin cambio de comportamiento. Licencia:
**Apache License 2.0** (ver `LICENSE`).

![Diagrama del proceso de Nwish con las 3 rondas de VERA](demo/proceso/diagrama-proceso.svg)

## El proceso paso a paso, con una hoja real

La serie usa una hoja cargada de contenido —la página 6 de un artículo
científico público de 32 páginas a dos columnas (OmniDocBench,
arXiv:2412.07626), con cuatro tablas de resultados y texto a dos
columnas— convertida con el binario v0.72 en modo fiel (la serie ilustra el
proceso; las cifras vigentes de la v0.97 están en «Lo nuevo»). Los renders del
Word son de **WordCraft** (renderizador de prueba); el documento final se
comprueba en Microsoft Word real, que puede paginar distinto.

**Paso 1 — La hoja original.** Así llega el PDF: no guarda «párrafos» ni
«tablas», guarda instrucciones de dibujo (letras en coordenadas,
rectángulos, líneas). El motor tiene que reconstruir la estructura.

![Hoja original del PDF](demo/proceso/paso1-original.svg)

**Paso 2 — Análisis y extracción.** El motor extrae el texto con su
posición y detecta la estructura: líneas, las dos columnas y las tablas
con sus pies. Las cajas de la imagen son las líneas de texto extraídas
(azul), las columnas (rojo y verde) y las regiones de tabla (naranja),
medidas sobre la propia hoja.

![Extracción con cajas detectadas](demo/proceso/paso2-extraccion.svg)

**Paso 3 — Reconstrucción.** Con esa estructura el motor escribe el
borrador del Word: párrafos y títulos con estilo, tablas reales de Word,
columnas de Word, formas e imágenes en su sitio. Como el contenido
fluye, esta hoja cae en otra página del Word convertido (el documento
completo pasa de 32 páginas en PDF a 37 en el render de prueba de la v0.97).

![Documento reconstruido](demo/proceso/paso3-reconstruccion.svg)

**Paso 4 — VERA, primera comprobación.** VERA (Verificación Estructural
por Referencia y Ajuste) compara el borrador contra el PDF original
elemento por elemento —posición, tamaño, color, huecos entre
elementos— y le comunica al motor las desviaciones. En este documento:
29 huecos verticales desviados y una métrica total de desviación de
2.336 pt; VERA pidió 73 ajustes.

![VERA primera comprobación](demo/proceso/paso4-vera.svg)

**Paso 5 — El motor reacomoda y VERA verifica.** El motor mueve y
reacomoda según el análisis (espaciados, anclas, tamaños, colores) y
VERA hace la segunda comprobación sobre el documento ya reacomodado:
los huecos bajan a 24 y la métrica a 1.419 pt.

![Reacomodo y segunda comprobación](demo/proceso/paso5-vera.svg)

**Paso 6 — Tercera comprobación y último ajuste.** VERA hace el
análisis final (20 huecos, métrica 1.178 pt) y el motor da el último
ajuste, verificado: si una ronda empeorara la medición siguiente, se
revierte y se entrega el mejor estado medido. Resultado de las 3
rondas en este documento: **huecos 29 → 17**, sin reversiones.

![Tercera comprobación y último ajuste](demo/proceso/paso6-vera.svg)

**Paso 7 — Resultado.** Original contra Word convertido. En el
documento completo de prueba la v0.72 conserva el **99,7 % del
contenido** y las **154 de 154 imágenes**, con 45 tablas reales de
Word (el bloque de autores ya no se cuenta como tabla) y 505 de 524
trazos vectoriales como formas nativas editables. Lo que todavía no sale igual está declarado abajo, en «Qué no
hace todavía».

![Original contra Word convertido](demo/proceso/paso7-lado-a-lado.svg)

## Lo nuevo en la v0.97 (desde la v0.86): auditoría externa cerrada

Una auditoría externa de la v0.86 señaló diez puntos; se verificó
afirmación a afirmación y se corrigió un punto por versión, medido en
los seis documentos de control en cada paso:

- **v0.87 (artefactos)**: un bloque `/Artifact` ya no se descarta a
  ciegas: pila BDC/BMC con clase leída de `/Type`+`/Subtype`;
  Header/Footer se conserva como encabezado/pie real y lo que la norma
  manda descartar (paginación, marca de agua, decoración) se cuenta
  por clase en el reporte. Nunca 100 % sobre lo mutilado.
- **v0.88 (contraste)**: quien quita un fondo re-comprueba el
  contraste al final: en modo limpio ya no queda texto blanco
  invisible sobre blanco al eliminar bandas, cuadros o sombreados.
- **v0.89 (cifrado)**: nunca se adivinan contraseñas. Sin clave
  válida la conversión se niega con **E006**, código de salida 1 y
  sin crear ni sobrescribir el `.docx` destino; la clave de
  propietario RC4 también abre.
- **v0.90 (glifos y bidi)**: un glifo de fuente de respaldo (el
  saltillo ʼ) se entrelaza por posición de glifo dentro de su
  palabra, y el árabe/hebreo en orden visual pasa a orden lógico
  con `w:rtl`/`w:bidi`, números y palabras latinas intactos.
- **v0.91 (denominador independiente)**: un censo del original,
  levantado antes de extraer, cuenta páginas declaradas, flujos
  legibles y operadores; un PDF truncado ya no puntúa 100 %.
- **v0.92 (tablas)**: bordes con color y grosor medidos del PDF
  (ya no gris fijo), combinación vertical de una línea con regla
  parcial y `gridSpan` desde la rejilla dibujada.
- **v0.93 (justificado)**: el justificado se decide por bordes
  alineados antes que el centrado; un párrafo justificado sin
  última línea corta ya no sale centrado.
- **v0.94 (formas y huecos)**: radio de esquina redondeada
  conservado, texto girado en el cuerpo como cuadro girado en modo
  fiel, hueco antes de forma en línea pagado, línea de título sin
  duplicar en limpio y marcador de lista medido (•/▪).
- **v0.95 (higiene y memoria)**: `LICENSE` en el paquete,
  `rust-version = "1.92"` declarado, pruebas sin rutas fijas y
  cota global de memoria/fragmentos contra bombas de operadores
  (degradado declarado E009, nunca abortar por asignación).
- **v0.96 (corpus)**: los sintéticos de v0.87–v0.95 viven como
  corpus de regresión ejecutable (`tests/corpus_regresion.rs`,
  manifiesto en `prueba/corpus-regresion/MANIFIESTO.md`); revertir
  una regla hace fallar el corpus.
- **v0.97 (refactor)**: las cuatro funciones gigantes se parten en
  fases con nombre claro sin cambio de comportamiento
  (`reconstruir` 3.005 → 200 líneas, `region_a_tabla` 2.316 → 246,
  `reconstruir_pagina` 1.778 → 150, `xml_documento` 1.294 → 204;
  el `document.xml` de los seis documentos es idéntico byte a byte
  al de la v0.96). Quedan funciones grandes declaradas como trabajo
  futuro con la misma red.

Medido en los seis documentos de control (modo fiel, render de
prueba WordCraft; documento de diagrama también con vara
LibreOffice): diagrama 8 → 8 páginas, 300 de 302 palabras en su
sitio (99,3 %, LibreOffice); científico 32 → 37 páginas (límite
declarado), 94,5 % de palabras presentes, 46 tablas reales, orden
de lectura 71,4 %; ejemplo visual 3 → 3, informe 5 → 5, catálogo
5 → 5 y artículo 3 → 3, en las páginas exactas del original.
Suite pública en frío desde el zip del release:
**814 + 12 + 2 + 11 + 9 del corpus de regresión, 0 fallos**
(1 ignorada: la bomba de 3.000.000 de operadores, corrida a mano).

## Lo nuevo en la v0.86 (desde la v0.76)

- **v0.73**: arcos verdaderos en las cápsulas redondeadas (el documento
  de diagrama de prueba bajó de 754 a 131 KB con el mismo contenido),
  rectángulo de texto de la forma corregido, nombres largos sin partir
  y bordes de anillo sin negro sólido.
- **v0.74**: verificación renderizada (las desviaciones visibles se
  cuentan en el reporte), primera reinterpretación semántica de VERA y
  escalera de formas predefinidas de Word. En el documento de diagrama:
  tablas inventadas 11 → 0, palabras en página distinta 23 → 0,
  desviaciones visibles 36 → 20.
- **v0.76**: orden XML de las formas con texto corregido según el
  esquema de Word (`txbx` antes que `bodyPr`), con un validador
  automático del orden de hijos en cada parte XML emitida — los
  renderizadores tolerantes lo mostraban bien, pero Word real podía
  dejar la forma vacía —; espaciado cero dentro de formas y cuadros;
  capas crecientes según el orden de dibujo; en páginas de diagrama
  los objetos se anclan a la página en X e Y; un racimo denso de
  cápsulas con texto sale como una forma editable por cápsula en vez
  de una imagen con los textos sueltos; una sola línea bajo el título
  con el hueco medido; el punteado del PDF se emite como punteado de
  Word; la verificación renderizada corre por defecto y una similitud
  baja se reporta como aviso, nunca «sin errores». En el documento de
  diagrama de prueba: desviaciones visibles 12 → 0, formas con texto
  194 → 230, trazos nativos 217 → 257 con 0 imágenes, todo el texto
  real y editable.

- **v0.77**: cabecera y título en su sitio (el portador del fondo ya
  no empuja el cuerpo), rótulos y flechas de diagrama anclados en su
  coordenada dentro del modelo, nombre a la forma superior que lo
  contiene, línea de título dorada y gruesa con el color medido del
  PDF, líneas punteadas hechas de rectángulos pequeños emitidas como
  punteado de Word, lista numerada que reinicia en 1 cuando el PDF
  reinicia, y VERA contando palabras fuera de sitio en el render. En
  el documento de diagrama: palabras en su sitio 259 → 300 de 302
  (99,3 %, vara LibreOffice).
- **v0.78**: tablas con filas altas y relleno de celda que ya no se
  cortan fila a fila (con guarda de rejilla pintada), celda con
  relleno que no se roba como cuadro, texto claro sobre panel con su
  color, viñeta dibujada como marcador de lista, cadena entera de
  sub/superíndices glifo a glifo, dos columnas sin partir en cada
  párrafo con sección final que equilibra, tarjetas de indicadores
  como cuadros con valor y etiqueta, y autodiagnóstico honesto: si
  algo se degrada, la similitud reportada se topa y se avisa. Tres
  documentos generales de prueba (informe, catálogo y artículo)
  quedan en las páginas exactas del original, con sus tablas
  recuperadas.

- **v0.79**: la evidencia auxiliar ya no crea tablas falsas (el
  documento científico recupera sus 45 tablas), panel con texto
  dentro reserva su sitio en el flujo y el ejemplo visual vuelve a
  sus 3 páginas exactas.
- **v0.80**: el hueco de cada figura se paga una sola vez en el
  flujo (antes dos o tres): el documento científico baja de 42 a
  38 páginas en el render de prueba.
- **v0.81**: el encabezado repetido ya no marca el margen superior
  (15 pt falsos frente a 51–62 reales): en un informe de prueba las
  palabras en su sitio pasan de 25 a 183.
- **v0.82**: rescate de columnas escalonadas por bandas de página y
  región mixta cuerpo+tabla partida: científico 38 → 37 páginas,
  orden de lectura 67,6 → 68,2 %.
- **v0.83**: el hueco anterior medido de una forma anclada se paga
  como espaciador delante de su portador.
- **v0.84**: todo hueco medido entre piezas en línea se paga una
  sola vez (los huecos menores de 20 pt se suprimían), sangría de
  lista medida, justificado y sangría francesa medidos, e
  instrumento de verificación honesto (denominador sobre el total).
- **v0.85**: la posición de un fragmento describe sus glifos
  visibles — las palabras pegadas tras una etiqueta («[11]Autor»)
  se separan —, el ítem de lista hereda el paso exacto del cuerpo
  y la racha de columnas previa encabeza su región. Científico:
  palabras presentes 91,2 → 94,4 %, orden 68,1 → 72,8 %.
- **v0.86**: panel alto paga su alto exacto, dentro de forma se
  conserva el paso medido, el descuento de hueco atraviesa reglas
  finas y la serif de LaTeX (Nimbus) se escribe con su gemela
  métrica Times New Roman en vez de sustituirse por una sans.

Medido en la v0.86 en el documento científico de prueba (32
páginas, dos columnas): palabras presentes 94,4 %, 46 tablas
reales. **Límite declarado:** la paginación sigue en 37 páginas en
el render de prueba frente a 32 del PDF; forzarla falseando el
documento se rechazó con evidencia.

## Qué hace

- **PDF → Word** (`.pdf` → `.docx`): extrae el texto con su posición, lo
  reconstruye en líneas, párrafos, títulos, listas, columnas y tablas, y
  escribe un `.docx` real (ZIP + XML de Word). Detecta tablas (con y sin
  bordes, giradas), notas al pie y texto girado; convierte las imágenes
  incrustadas (JPEG, PNG, JPEG 2000, CCITT G3/G4, JBIG2, CMYK/YCCK) y
  conserva fuentes, tamaños, colores y posiciones.
- **Word → PDF** (`.docx` → `.pdf`): lee `word/document.xml`,
  `word/styles.xml` y `word/numbering.xml`, mide el texto con las
  métricas reales de las fuentes, corta renglones, justifica, pagina y
  escribe el PDF con las fuentes incrustadas.
- **PDF cifrado**: abre PDFs protegidos con **AES-256** (revisiones 5 y
  6) y RC4 con contraseña de usuario o de propietario. Nunca adivina
  contraseñas: sin contraseña, o con una incorrecta, la conversión se
  niega con el error **E006** y el código de salida 1, sin crear ni
  sobrescribir el `.docx` destino (v0.89).
- **Artefactos, contraste y denominador honesto** (v0.87–v0.91): el
  Header/Footer marcado `/Artifact` se conserva como encabezado/pie
  real y todo descarte se cuenta por clase; en modo limpio el
  contraste se re-comprueba tras quitar fondos (nada de blanco
  invisible); un censo independiente del original impide que un PDF
  truncado puntúe 100 %.
- **Glifos de respaldo y texto RTL** (v0.90): el saltillo ʼ de una
  fuente de respaldo queda dentro de su palabra y el árabe/hebreo en
  orden visual pasa a orden lógico con `w:rtl`/`w:bidi`.
- **Tablas y justificado medidos** (v0.92–v0.93): bordes con color y
  grosor del PDF, `vMerge`/`gridSpan` desde la rejilla dibujada y
  justificado decidido por bordes alineados, no por el centro.
- **Cota de memoria** (v0.95): un stream diminuto que se expande a
  millones de operadores degrada declarado (E009) en vez de agotar
  la memoria.
- **VERA en 3 rondas** (v0.64): tras reconstruir, VERA analiza el
  borrador contra el PDF, el motor reacomoda, VERA verifica, el motor
  corrige, VERA hace el análisis final y el motor da el último ajuste
  verificado. Mide posición, huecos, contención, capas, relaciones y
  tipo de elemento. `vera-ojos` (binario aparte) hace la comparación
  **por píxeles** renderizando ambos documentos.
- **Figuras nativas** (v0.66–v0.72): polilíneas, curvas, conectores y
  formas giradas salen como formas nativas de Word con sus coordenadas
  exactas, no como imagen; cada reporte declara cuántos trazos salieron
  nativos y cuántos rasterizados. En los diagramas, el texto que vive
  dentro de una figura cerrada va **dentro de la forma** y viaja con
  ella (v0.72). Los paneles de fondo quedan detrás del texto y las
  etiquetas se atan a su figura (v0.65).
- **Formas predefinidas y verificación renderizada** (v0.73–v0.74):
  las cápsulas redondeadas salen con arcos verdaderos y como forma
  predefinida de Word (rectángulo redondeado, óvalo, rombo…) conservando
  colores, contorno y texto dentro; el borrador se renderiza con el
  renderizador de prueba y las desviaciones visibles se cuentan con
  número en el reporte, y VERA puede ordenar reinterpretar el tipo de
  un elemento (una tabla que no es tabla, un texto que pertenece a una
  forma) dentro de sus 3 rondas.
- **Formas válidas y diagrama anclado a página** (v0.76): el XML de
  cada forma con texto sigue el orden del esquema de Word, verificado
  por un validador automático en cada conversión; las capas siguen el
  orden de dibujo del PDF; los objetos de una página de diagrama se
  anclan a la página y un racimo denso de cápsulas se descompone en
  una forma editable por cápsula.
- **Unidad de diagrama e índice heredado** (v0.75): una fila de textos
  que en el PDF vive cada uno dentro de su forma cerrada se reparte,
  cada texto dentro de su forma, todo o nada; el paso medido entre
  renglones se emite exacto y las láminas de diagrama cierran con
  salto; el índice de marcadores del PDF (`/Outlines`) entra como
  marcadores de navegación del Word, sin inventar un índice visible.
- **Nunca inventa contenido**: si el PDF no trae índice, el Word no
  trae índice. Cada arreglo del motor es una regla general para
  cualquier PDF, medida en documentos de control y corpus de
  regresión; si mejora un documento y rompe otro, se rechaza.

## Qué no hace todavía (límites declarados)

- **Correspondencia exacta de páginas**: el contenido fluye y Word
  pagina con sus medidas (el documento científico de prueba: 32
  páginas en PDF, 37 en el render WordCraft). Es el hueco más visible
  en modo fiel.
- **Racimos multicolor**: un grupo denso de trazos de muchos colores
  puede salir como imagen (una forma libre de Word lleva una sola
  pintura); se cuenta en la métrica de trazos de cada reporte.
- **Gráficas nativas, SmartArt complejo y video** no se convierten a
  objetos nativos de Word: quedan como imagen de respaldo o aviso.
- **Fórmulas** quedan como texto, no como ecuaciones de Word.
- **Cifrado por certificado** y poner contraseña al `.docx` de salida
  no están implementados. El color ICC completo tampoco (algún panel
  puede salir con un tono ligeramente distinto).
- **Texto girado**: en el margen lateral sale como cuadro girado en
  su sitio (v0.71) y dentro del cuerpo también, en modo fiel
  (v0.94); en modo limpio queda párrafo editable horizontal.
- **Funciones grandes restantes**: tras el refactor de la v0.97
  quedan funciones de 500–935 líneas declaradas como trabajo futuro
  con la misma red (corpus + `document.xml` idéntico).
- **Confirmación en Word real**: la medición visual usa el
  renderizador de prueba (WordCraft) y LibreOffice como vara; la
  confirmación en Microsoft Word real sigue pendiente y manda sobre
  cualquier render.
- **Nwish OCR no está incluido**: es una pieza privada aparte (lee
  texto de páginas escaneadas); este repositorio es solo el motor de
  conversión, que funciona sin él.

## Ejemplo visual (demo de 3 páginas)

![Antes y después: a la izquierda el PDF original, a la derecha el Word convertido con Nwish v0.97](demo/antes-despues.svg)

El demo de 3 páginas sobre el propio motor (encabezados, tabla, figura,
formas vectoriales, fotos y listas) se regenera con cada versión y se
puede ver página por página en [EJEMPLO.html](EJEMPLO.html). La imagen
de arriba es el render de la v0.97 (re-renderizado con el binario
v0.97, no reetiquetado): 733 palabras en el Word, 2 tablas, 3
imágenes y 3 formas nativas en su sitio, y pagina en 3 páginas,
igual que el original.

## Construir


```sh
cargo build --release
```

El binario queda en `target/release/nwish` (y `target/release/vera-ojos`).
Hace falta una toolchain estable de Rust **1.92 o posterior** (suelo
declarado como `rust-version` en `Cargo.toml`: lo imponen las
dependencias `hayro-ccitt` 0.5 y `hayro-jbig2` 0.4); las dependencias
se descargan de crates.io (`Cargo.lock` fija las versiones exactas).


## Uso


```sh
# Word a PDF
nwish entrada.docx salida.pdf [--fuentes DIR] [--log archivo.log]

# PDF a Word
nwish pdf-a-word entrada.pdf salida.docx [--modo fiel|limpio] [--password <contraseña>] [--log archivo.log] [--vera-ojos]
```


Ejemplos:

```sh
nwish pdf-a-word libro.pdf libro.docx
nwish pdf-a-word libro.pdf libro.docx --modo limpio
nwish pdf-a-word protegido.pdf protegido.docx --password mi-clave --log conversion.log
nwish informe.docx informe.pdf --log conversion.log
```


Los flags (`--log`, `--fuentes`, `--password`, `--modo`, `--vera-ojos`)
pueden ir en cualquier posición.


### Códigos de salida (PDF a Word)

| Código | Significado |
| ------ | ----------- |
| 0 | Conversión completada sin avisos |
| 1 | PDF corrupto o no convertible, o error al leer/escribir archivos (incluye E006: PDF cifrado sin contraseña o con contraseña incorrecta) |
| 2 | Conversión completada **con avisos** (revisar el reporte) |
| 3 | Uso incorrecto (faltan argumentos o `--modo` no válido) |

Word a PDF usa solo 0 (bien) y 1 (error). Con `--vera-ojos`, si la
verificación visual encuentra desajustes, la salida es 2 aunque la
conversión no tuviera avisos.


## Los dos modos de salida (PDF a Word)

- **`fiel`** (por defecto, `--modo fiel` o `fiel-al-pdf`): máxima
  fidelidad al PDF original — anclas, secciones y formas para que el
  documento se vea como el original. Pensado para libros.

- **`limpio`** (`--modo limpio` o `editable-limpio`): documento
  editable — estilos reales de Word, párrafos fluidos y pocas formas.
  Pensado para documentos de trabajo que se van a seguir editando.


## Cifrado (AES-256)

Nwish abre PDFs cifrados con AES-256 (revisiones 5 y 6 de PDF 2.0) y RC4.
La contraseña se pasa con `--password`; puede ser la de usuario o la de
propietario (ambas abren el documento). Si el PDF está cifrado y no se
da contraseña, o la contraseña es incorrecta, la conversión se niega
con el error `E006 — PDF cifrado sin contraseña` y código de salida 1.
Los permisos del documento (`/Perms`) se leen pero no se imponen.


## Pruebas

```sh
cargo test --release
```

La suite tiene **814 pruebas de biblioteca + 12 + 2 + 11 del binario
+ 9 del corpus de regresión** (v0.97, suite pública en frío desde el
zip del release, 0 fallos; 1 ignorada: la bomba de 3.000.000 de
operadores). La mayoría son pruebas unitarias autocontenidas; unas pocas
necesitan archivos de prueba que **no forman parte de este repositorio**
y se saltan si no están:

- **Pruebas con un documento de prueba** (`NWISH_PDF_PRUEBA`): 6
  pruebas (`volcado_trazos_diminutos_pp1_6`,
  `racimo_corona_sobrevive_a_partir_imposicion`,
  `todos_los_racimos_logo_rasterizan`,
  `lomo_duplicados_descartados_y_resto_emitido`,
  `secuencias_borrador_modelo_cuadran` y
  `sonda_imagenes_descartadas_por_cropbox`) leen el PDF que apunte la variable de entorno
  `NWISH_PDF_PRUEBA` y **se saltan** si no está puesta o el archivo
  no existe (`src/lib.rs`, `ruta_pdf_prueba`).

### Fixtures de prueba

- **Cifrado AES-256 / RC4** (`src/pdf_entrada_cifrado_aes.rs`, 16 pruebas):
  los fixtures son sintéticos (generados con qpdf a partir de
  `prueba/fixtures-aes256/generar_base.py` + `generar_fixtures.sh`) y se
  leen de `prueba/fixtures-aes256/` en tiempo de compilación de las
  pruebas (`include_bytes!`). Los PDF de los fixtures **no forman parte
  de este repositorio** (el push no admite binarios): sin ellos,
  `cargo test` no compila; `cargo build` sí. Para correr las 12 pruebas
  que los usan, genera los fixtures con `generar_fixtures.sh` o usa el
  zip del release, que sí los trae. Las 4 pruebas restantes son vectores
  puros NIST (SHA-256, SHA-384/512, AES-256-CBC, AES-128-CBC) y no
  necesitan fixtures.
- **Color CMYK / YCCK** (8 pruebas): `app14_de_las_figuras_es_ycck`,
  `portada_estrella_amarilla_y_cielo_azul`,
  `venus_sol_amarillo_no_rosa`, `img283_verde_no_violeta`,
  `fig13_se_convierte_a_rgb_azul_claro`,
  `fig12_se_convierte_a_rgb_oscura_como_el_pdf`,
  `marca_app14_cero_usa_la_ruta_cmyk_plano`
  (en `src/pdf_entrada.rs`) y
  `jpeg_cmyk_con_smask_se_compone_sobre_blanco`
  (en `src/pdf_entrada_imagenes.rs`). Estos tests leen sus JPEG de
  `prueba/fixtures-cmyk/` en tiempo de ejecución y **se saltan**
  (pasan sin hacer nada) si los archivos no están: esas imágenes se
  extrajeron de un documento de prueba y no forman parte del
  repositorio. Para correrlos, hay que aportar los JPEG con esos
  nombres en `prueba/fixtures-cmyk/`.

Las contraseñas que aparecen en el código de esas pruebas
(`usuario44`, `propietario44`) son **contraseñas de prueba inventadas
para los fixtures**; no protegen ningún documento real ni son
credenciales de ningún servicio.


## Documentación

- `TESTS.md` — resultados de pruebas anonimizados (v0.97): suite,
  corpus de regresión y documentos de control con etiquetas genéricas.
- `prueba/corpus-regresion/MANIFIESTO.md` — manifiesto del corpus de
  regresión de la auditoría (fixture, regla, defecto, expectativa);
  los PDF del corpus van en el zip del release, no en este
  repositorio (el push no admite binarios), igual que los fixtures
  AES/RC4: sin ellos `cargo test` no corre el corpus, `cargo build`
  sí.
- `COMO-FUNCIONA.md` — qué es el motor, cómo funciona por dentro, por qué se hizo así y qué lo hace único (arquitectura, librerías propias y externas,
algoritmos, VERA, color, cifrado, límites).
- `demo/proceso/` — diagrama del proceso y serie paso a paso con una hoja real (las imágenes de arriba).
- `demo/diagrama-flujo.html` — diagrama de flujo animado del motor (leer → extraer → reconstruir → escribir → verificar → Word), con sus ramas; la tarjeta de datos es de una versión anterior, el flujo sigue vigente.
- El historial de versiones publicadas está en [Releases](../../releases), un release por versión con el zip del motor.
- `examples/` — sondas de texto para inspeccionar PDFs durante el
  desarrollo (`cargo run --example inspeccionar -- archivo.pdf`).

Los documentos de historial por versión (registro de mejoras y
retroalimentación de cada avance) no están en este repositorio: nombran
los documentos internos de prueba. El análisis de pruebas público está
en `TESTS.md`.

## Estructura del código

| Módulo | Papel |
| ------ | ----- |
| `src/pdf_entrada*.rs` | Lectura de PDF (lopdf), texto, imágenes, dibujos, formularios, filtros, reparación de PDFs dañados y descifrado AES-256/RC4 |
| `src/reconstruccion*.rs` | Reconstrucción: líneas, párrafos, títulos, listas, figuras, páginas |
| `src/docx_salida.rs`, `src/docx.rs` | Escritura y lectura de `.docx` (ZIP + XML de Word) |
| `src/diseno.rs`, `src/pdf.rs`, `src/fuentes.rs` | Word a PDF: diseño, paginación y escritura del PDF |
| `src/vera.rs`, `src/vera_ojos.rs` | Verificación estructural por referencia y ajuste (VERA) |
| `src/modelo.rs`, `src/documento_logico.rs` | Modelo de documento compartido |
| `src/registro_logs.rs` | Registro de conversión y códigos de error (E001–E006…) |
| `src/bin/nwish.rs` | CLI |
| `src/bin/vera_ojos.rs` | CLI de verificación visual por píxeles |

## Licencia

Apache License 2.0 — ver el archivo `LICENSE`.
