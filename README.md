# Nwish — motor offline de conversión Word a PDF y PDF a Word (para Amaranto)

Motor en Rust que convierte un `.docx` en PDF y un PDF en `.docx`
sin internet y sin servidor. Corre en el teléfono (vía JNI) o en la
computadora.

## Cómo funciona

```
.docx  ->  Lectura (zip + quick-xml)  ->  Modelo de documento
       ->  Diseño (medir, cortar renglones, paginar)
       ->  Escritura del PDF (printpdf, fuentes incrustadas)
       ->  .pdf

.pdf   ->  Lectura (lopdf)            ->  Texto con posición
       ->  Reconstrucción (líneas, párrafos, títulos, tablas)
       ->  Escritura del .docx (zip + XML de Word a mano)
       ->  .docx
```

- `src/docx.rs` — abre el ZIP y lee `word/document.xml`: párrafos,
  corridas, negrita, cursiva, tamaño, alineación, espaciado,
  tamaño de página y márgenes.
- `src/modelo.rs` — el documento como datos: párrafos y corridas.
- `src/fuentes.rs` — carga los TTF y mide el texto con sus
  métricas reales (avance de cada glifo).
- `src/diseno.rs` — corta los párrafos en renglones según el ancho
  útil, aplica la alineación (incluido justificado) y pagina.
- `src/pdf.rs` — dibuja las páginas con printpdf.
- `src/estilos.rs` — lee `word/styles.xml`: estilos de párrafo y
  de carácter, con herencia por `basedOn` y valores por defecto del
  documento; el formato directo gana sobre el estilo. Devuelve
  avisos de los estilos que no se entienden.
- `src/numeracion.rs` — lee `word/numbering.xml`: niveles de lista
  (numerados, con viñetas, letras, romanos), sus textos, inicios y
  sangrías, y formatea las etiquetas ("1.", "2.1.", "•").
- `src/pdf_entrada.rs` — abre el PDF con lopdf e interpreta su
  content stream: texto con posición, color, enlaces (/Link),
  imágenes (XObject /Image, JPEG, FlateDecode, JPX, CCITT y JBIG2)
  y las líneas de borde dibujadas (bordes de tabla) para detectar
  las filas; también registra las líneas finas (subrayados y
  tachados dibujados) y los degradados (shading) como sombreado.
  Desde la v0.14 marca cada fragmento e imagen con su MCID (pila
  BDC/EMC, con la pila guardada y restaurada dentro de cada Form
  XObject) y lee el árbol de estructura del PDF. Desde la v0.15
  lee además AcroForm (campos y valores), la visibilidad de las
  capas OCG, los adjuntos /EmbeddedFiles, los destinos /Dests y
  /GoTo, las etiquetas de página /PageLabels y el cifrado (RC4
  con contraseña por `--password`); agrupa los dibujos densos
  cercanos en un solo rasterizado. Desde la v0.16 repara la tabla
  xref y el trailer cuando vienen dañados (reescanea los objetos,
  corrige los /Length de los streams y reconstruye la tabla) y
  solo acepta la reparación si recupera contenido legible. Desde
  la v0.17 parsea los ToUnicode por tokens (pares con destino
  vacío y bfrange con lista), acepta nombres de glifo de un
  carácter en Type3, lee el modo vertical /WMode con sus métricas
  /W2 y reordena el texto bidireccional por rachas RTL; resuelve
  los espacios de color Lab, Separation y DeviceN (funciones de
  tinte 0/2/3, Lab→RGB con punto blanco D50 y Bradford a D65);
  aproxima los degradados Gouraud/Coons y los patrones de mosaico
  con su color dominante y avisa; entiende el operador gs
  (transparencia ca/CA, modos de fusión BM y máscaras SMask); lee
  los metadatos XMP al core.xml; no inventa el marcador de página
  vacía; y si una página sale vacía pese a traer contenido
  (/Length corto con carga estricta exitosa), intenta la reparación
  completa una vez y solo la acepta si recupera contenido legible.
  Desde la v0.18 lee además las imágenes inline BI/ID/EI (con su
  propio descompresor de streams, porque lopdf no descomprime
  ASCII85+Flate), los filtros LZW, ASCIIHex, RunLength y Brotli
  (este por dlopen de libbrotlidec), detecta JavaScript para
  avisar en el reporte, convierte /PageLabels a pgNumType, rota
  toda la geometría de las páginas giradas sin etiquetar a
  espacio de visualización antes de reconstruir y repara el
  /Length indirecto a objeto inexistente y el endobj perdido
  tras endstream.
- `src/estructura.rs` — (nuevo en v0.14) recorre /StructTreeRoot
  en profundidad y devuelve, por (página, MCID), el rol del
  elemento (H1/H2/H3, P, Lista, Figura…), su orden en el árbol,
  el /Alt de las figuras y el /Lang (mayoría del contenido, si no
  el del catálogo), resolviendo roles por /RoleMap.
- `src/anchos_base.rs` — anchos AFM de los 14 tipos estándar de
  PDF (Helvetica, Times, Courier y variantes, Symbol,
  ZapfDingbats), generados desde los .afm del sistema: miden el
  texto cuando el PDF no trae /Widths en la fuente.
- `src/reconstruccion.rs` — agrupa el texto en líneas, párrafos,
  títulos, listas, tablas (con celdas combinadas), notas al pie y
  texto en columnas o girado. Desde la v0.14, en un PDF etiquetado
  ordena las líneas por el orden del árbol de estructura (si al
  menos la mitad de los fragmentos del grupo lo trae; si no, por
  coordenadas como antes) y promueve los títulos por su rol
  (H1/H2/H3; el rol P no degrada un título grande). Desde la v0.16
  conserva como bloque propio las imágenes de ancho completo entre
  columnas (antes se perdían en silencio) y une las palabras
  partidas por guión al final de renglón. Desde la v0.18 reinicia
  cada lista numerada nueva con su startOverride, centra las
  imágenes y alinea a la derecha con sangría medida (portada de
  evolución) y registra como línea el subrayado que es un
  polígono fino en vez de un rectángulo. Desde la v0.20
  decide el sombreado de celda por contraste (WCAG ≥ 4,5,
  nunca en celda vacía) y distingue el texto corrido a 2
  columnas de las tablas sin bordes por el flujo de lectura.
  Desde la v0.21 el sombreado de párrafo sale de los
  rectángulos sólidos que tiene detrás (misma regla de
  contraste), el texto claro sin fondo se oscurece a negro
  en un doble post-pase, los dibujos rasterizados con menos
  de 0,1% de tinta se descartan y los rectángulos blancos en
  línea también. Desde la v0.31 es el pase de organización
  visual: márgenes por mediana de página (no por el mínimo
  global), secciones reales a 2 columnas
  (`Bloque::CambioColumnas`, sectPr continuo con `w:cols`),
  folios detectados por página (`es_folio_pagina`, con pie
  par/impar), capitulares fusionadas a la primera línea
  (`fusionar_capitulares`, con `w:dropCap`) y figuras
  recogidas en su columna lateral
  (`recoger_figuras_en_columna`); el umbral de banda de
  columnas sube de 0,4 a 0,5.
- `src/docx_salida.rs` — escribe el `.docx` a mano (zip + XML):
  estilos, numeración real (`numbering.xml`), hipervínculos,
  notas al pie (`footnotes.xml`), encabezado con la imagen de
  fondo, imágenes incrustadas y colores de texto. Desde la v0.14
  escribe el estilo Heading3, el idioma del documento (`w:lang`)
  y la descripción de cada imagen (`descr` en `wp:docPr` y
  `pic:cNvPr`). Desde la v0.15 escribe los controles de contenido
  de formulario (`w:sdt`), los marcadores y enlaces internos
  (`w:bookmark`, `w:hyperlink w:anchor`) y valida cada parte XML
  con quick-xml antes de meterla en el ZIP. Desde la v0.18
  escribe pgNumType por sección, centra las imágenes (`jc`) y la
  sangría derecha medida, y emite el startOverride de cada lista
  numerada. Desde la v0.31 emite secciones continuas a 2 columnas
  (`w:cols`), el pie par/impar con campo PAGE
  (`evenAndOddHeaders`, `footer2.xml`, `settings.xml`), las
  capitulares (`w:framePr w:dropCap`) y el fondo y las sangrías
  de las figuras recogidas en su columna lateral, y recorta el
  ancho de las tablas al ancho útil de la sección.
- `src/pdf_a_word.rs` — orquesta la conversión PDF a Word y
  devuelve el reporte de lo convertido y lo degradado.
- `src/progreso.rs` — aviso de progreso por etapa y por página (miniatura de la app).
- `src/android.rs` — puente JNI para la app Android (característica `android`).

## App Android (v0.52)

En `android/` está la app de Nwish para Android (Kotlin + Jetpack Compose, estilo de
vidrio de Amaranto). Elige un PDF, lo convierte a Word en el teléfono y muestra una
miniatura de la hoja que se va armando. El motor Rust se compila como biblioteca
nativa (`libnwish.so`, característica `android`) y se llama por JNI
(`src/android.rs`). Amaranto le puede pedir conversiones con la acción
`com.solais22.nwish.action.PDF_A_WORD`; solo las apps firmadas con la misma clave
pueden llamarla. El APK lo compila y publica `.github/workflows/android.yml`.

## Probarlo

```sh
cargo build --release
cd prueba
python3 generar_prueba.py   # crea prueba.docx y prueba-imagen.png
../target/release/nwish prueba.docx prueba.pdf   # 6 páginas
cd ..

# PDF a Word:
./target/debug/nwish pdf-a-word entrada.pdf salida.docx

# Pruebas sintéticas de PDF a Word (listas, tabla fusionada,
# columnas, notas al pie, texto girado):
python3 prueba/sinteticos/generar_sinteticos.py
python3 prueba/sinteticos/generar_girado.py
soffice --headless --convert-to pdf --outdir /tmp/lo-sint prueba/sinteticos/*.docx
./target/debug/nwish pdf-a-word /tmp/lo-sint/listas.pdf prueba/sinteticos/listas-convertido.docx
./target/debug/nwish pdf-a-word /tmp/lo-sint/tabla-fusionada.pdf prueba/sinteticos/tabla-fusionada-convertido.docx
./target/debug/nwish pdf-a-word /tmp/lo-sint/columnas.pdf prueba/sinteticos/columnas-convertido.docx
./target/debug/nwish pdf-a-word /tmp/lo-sint/notas.pdf prueba/sinteticos/notas-convertido.docx
./target/debug/nwish pdf-a-word /tmp/girado.pdf /tmp/girado.docx
```

Documento de prueba permanente: el programa del simposio
(`~/workspace/user/files/Programa_I_Simposio_2026_2_oj7h.pdf`,
4 páginas). Cada versión del motor debe convertirlo a un `.docx`
100% funcional:
`./target/debug/nwish pdf-a-word ~/workspace/user/files/Programa_I_Simposio_2026_2_oj7h.pdf prueba/programa-simposio.docx`

## Alcance de la v0.1

Word a PDF — sí hace: párrafos, corridas con negrita/cursiva/tamaño,
alineación (izquierda, centro, derecha, justificado), espaciado,
interlineado, tamaño de página y márgenes del documento.

Todavía no (Word a PDF): tablas (su texto sale como párrafos
sueltos), imágenes, encabezados y pies, notas al pie, modelado fino
de texto (kerning, ligaduras, rustybuzz).

## Alcance de la v0.2 (Word a PDF: estilos y listas)

Sí hace: lee `styles.xml` y aplica los estilos de párrafo y de
carácter (Título 1, Título 2, Título, Normal, etc.) con su tamaño,
negrita, cursiva, color, alineación, espaciado e interlineado,
siguiendo la herencia `basedOn` y los valores por defecto del
documento; el formato directo del documento gana sobre el estilo
cuando existe (probado: un Título 1 con tamaño directo de 20 pt
sale a 20 pt y un Título 2 con `bold=false` directo sale sin
negrita). Los estilos que no se entienden se ignoran sin romper la
conversión y se anotan como avisos del CLI. **Listas**: lee
`numbering.xml` y resuelve listas numeradas y con viñetas (también
letras y romanos), con su etiqueta real ("1.", "2.1.", "•"), su
sangría por nivel y su formato; soporta 2 niveles de anidación (la
numeración compuesta "%1.%2." y las viñetas anidadas); el
`contextualSpacing` de los estilos quita el espacio entre ítems
seguidos de la misma lista, como en Word. La familia de fuente del
estilo no se aplica todavía: el PDF solo incrusta Liberation Sans
(no hay otras familias instaladas en el entorno).

Todavía no (Word a PDF): notas al pie, ni modelado fino de texto.

## Alcance de la v0.3 (Word a PDF: tablas, imágenes, encabezados y pies)

Sí hace: **tablas reales** — lee `tblGrid` (anchos de columna),
`tblCellMar` (márgenes de celda), `gridSpan` (celdas combinadas),
los bordes de la tabla y de cada celda (del estilo de tabla en
`styles.xml` y del formato directo) y el sombreado de celdas
(`w:shd`); dibuja los bordes con su grosor y color y el sombreado
detrás del texto; el texto dentro de la celda se ajusta en varias
líneas y la fila crece en altura; si una tabla no cabe en la
página, se parte entre páginas repitiendo la fila de encabezado
(`w:tblHeader`). **Imágenes** — lee las relaciones de imagen
(`a:blip r:embed` + `wp:extent`) y las dibuja en su lugar y tamaño
(PNG y JPEG), respetando el ancho disponible y la proporción; si
una imagen no cabe en la página, pasa a la siguiente. **Encabezados
y pies** — lee las partes de encabezado y pie de la sección y las
dibuja en cada página, en su posición (encabezado arriba, pie
abajo); **números de página**: resuelve el campo `PAGE`
(`w:fldChar` + `w:instrText`, incluido su resultado en caché, que
se descarta) y cada página muestra su número real. El documento de
prueba (`prueba/generar_prueba.py`) ahora incluye una tabla con
fila de encabezado y sombreado, una tabla larga de 30 filas que se
parte entre páginas, una imagen PNG generada con Python y un
encabezado/pie con número de página; el PDF resultante tiene 6
páginas y todo lo anterior se verificó por texto (`pdftotext`) y
por render (`pdftoppm`).

Todavía no (Word a PDF): notas al pie, formas básicas, ni modelado
fino de texto.

## Alcance de la v0.2 (PDF a Word)

Sí hace: extrae el texto con su posición y lo reconstruye en líneas,
párrafos y títulos (por tamaño de fuente); detecta tablas por
columnas alineadas y las escribe como tablas reales de Word, con
las filas delimitadas por los bordes dibujados del PDF (líneas y
rectángulos del content stream), así que las tablas con columnas
mal alineadas y las de renglón apretado se detectan bien; las filas
llevan `w:cantSplit`, así que ninguna fila de tabla se parte entre
páginas (la fila de encabezado sigue repitiéndose con
`w:tblHeader`);
**imágenes**: las incrustadas (JPEG y FlateDecode/PNG) van al
`.docx` en su lugar y tamaño; la imagen de fondo de cada página
(membrete) va como encabezado detrás del texto; si la primera
página es solo una imagen de página completa, es la portada: va a
sangre en su propia sección (márgenes cero, imagen en línea a
612×792 pt) y sin encabezado ni pie (`w:titlePg` y un encabezado
de primera página vacío, `header2.xml`), así no se duplican los
logos ni aparece la banda azul del membrete en la portada; **hipervínculos**:
anotaciones /Link reales y texto con forma de URL (http/https/www)
se escriben como hipervínculos clicables de Word; **colores**: el
color de cada corrida se conserva (el título azul oscuro ya no sale
en negro); **listas**: viñetas (• y los caracteres de viñeta de
Word, U+F0B7/U+F0A7) y numeradas se escriben como numeración real
de Word (`numbering.xml`, con niveles por sangría); **celdas
combinadas**: `gridSpan` (por extensión del texto y por la ausencia
del borde vertical dibujado) y `vMerge` (celda con 2+ líneas cuya
fila siguiente tiene la celda vacía, con la línea de la celda
centrada a 0.5 pt detectada por sub-líneas de línea base fina);
**notas al pie**: el texto pequeño al final de la página se
reconoce por el hueco grande que lo separa del cuerpo y se escribe
como notas reales de Word (`footnotes.xml`), con sus referencias
(superíndices) en el texto; **texto en columnas**: se detecta la
banda vertical vacía entre columnas (rechazando tablas, cuyas filas
comparten la misma y a ambos lados) y se reconstruye columna por
columna; **texto girado** (90°/270°): se extrae en orden de lectura
aproximado y se anota en el reporte. **Fuentes**: cada corrida lleva
la familia de la fuente del PDF (`w:rFonts`, p. ej. Montserrat, y
también los estilos Normal/Heading1/Heading2), y los anchos de
columna se calculan con las métricas reales de esa fuente
(`/Widths` y `/W` del PDF); el interlineado de las celdas se mide
del PDF (mediana de los huecos entre líneas de una misma celda) y
se escribe como múltiplo del sencillo de Word (1.22× en el
programa del simposio), con `after=0` en los párrafos de celda, así
las filas quedan con la altura del original y la paginación cae en
el mismo sitio (4 páginas, primer corte en 11:50 como el original).
El reporte del CLI lista
párrafos, títulos, tablas y filas, imágenes, hipervínculos, ítems
de lista, notas al pie, páginas en columnas y páginas con texto
girado, además de los avisos de lo degradado.

## Alcance de la v0.3 (PDF a Word: fondo contra en línea, formato de hoja)

**Imágenes de fondo contra imágenes pegadas**: cada imagen se clasifica
por su geometría y su orden de dibujo (cada fragmento y cada imagen lleva
su número de orden del content stream). Fondo: cubre casi toda la página
(≥80% de ancho y de alto) y hay texto encima dibujado después de ella
(primero se dibuja el fondo, luego el texto). Fondo común: la misma imagen
(mismo objeto, mismo rectángulo ±2 pt) se repite en 2+ páginas (membrete
o logo de encabezado) y va al encabezado aunque sea pequeña. En línea:
todo lo demás, incluida la portada (página completa sin texto encima).
Dudosa: cubre casi toda la página pero el texto que tapa se dibujó antes
que ella (la imagen tapa el texto): se deja en línea y se anota en el
reporte. El encabezado admite varios fondos (fondo a página completa +
logo, cada uno anclado detrás del texto en su posición y tamaño);
un fondo distinto en otra página que no sea común se descarta con aviso
(como en la v0.2). **Formato de hoja y orientación**: el MediaBox de cada
página (y su /Rotate) define el tamaño y la orientación de la sección del
`.docx` (`pgSz` en twips, con `w:orient="landscape"` cuando es apaisada);
se reconocen los formatos comunes (Letter, Legal, A4, A5, A3, Tabloid,
Executive, B5, A6) y se informan en el reporte ("Letter vertical × 4
páginas"); si el PDF mezcla tamaños u orientaciones, cada racha de
páginas iguales es una sección separada (`Bloque::CambioSeccion`, salto
nextPage); con /Rotate 90/270 se intercambian ancho y alto y se avisa
que el orden de lectura del texto en esas páginas es aproximado (las
coordenadas del contenido no se giran). La portada usa el tamaño de la
primera página (antes era Carta fijo). **Corrección de un bug de la v0.2**:
las imágenes FlateDecode sin `DecodeParms` (como las que escribe
LibreOffice) se decodificaban con columnas=1 y bpc=1 y salían negras;
ahora columnas y bpc toman los valores de la propia imagen (su ancho y
su BitsPerComponent). El reporte del CLI (v0.3) lista el formato de hoja
por rachas, las páginas giradas, las imágenes de fondo en el encabezado
y las dudosas. Pruebas: el conejillo de indias sigue igual (4 páginas,
Letter vertical, 9 párrafos, 4 títulos, 4 tablas/29 filas, portada a
sangre, Montserrat, enlace de Zoom) y el sintético `fondo-horizontal`
(A4 apaisado, fondo + logo en el encabezado y casa en línea, verificado
en LibreOffice) y `mezcla-formatos` (Carta vertical + A4 horizontal en
dos secciones).

## Alcance de la v0.4 (PDF a Word: fidelidad de paginación)

**Problema**: el sintético `fondo-horizontal` (3 páginas A4 apaisado)
salía en 2 páginas en LibreOffice: el texto estaba, pero más compacto
y cabía en menos páginas. Causa: el motor nunca medía el interlineado
ni el espacio-después de los párrafos del cuerpo; el estilo Normal
escribía siempre 6 pt después y el sencillo (línea 240). El original
usa 11 pt Noto Serif con paso de 17.25 pt (1.57×) y 10 pt después, así
que cada párrafo de 2 líneas medía 36 pt en vez de 44.5 pt (~19% más
compacto) y las 3 páginas se volvían 2.

**Corrección**: el motor ahora mide del PDF el paso entre baselines del
cuerpo (mediana de hueco/tamaño, limitada a 1.0–2.0) y el espacio
después de párrafo (mediana de hueco − paso×tamaño, limitada a 0–30 pt),
también entre ítems de lista; cada párrafo Normal del cuerpo escribe
`<w:spacing w:after="{después}" w:line="{paso×tamaño}" w:lineRule="exact"/>`
(el estilo Normal queda sin espaciado: los títulos heredan su línea y
con exacto se cortarían). El título que abre el documento (sin portada)
lleva su "antes" medido de su primera base en el PDF (margen 72 pt +
antes + ascendente ≈ tamaño, limitado a 0–48 pt; en LibreOffice el
"antes" se aplica al inicio del documento y se ignora tras un salto de
página). El párrafo de una imagen en línea lleva el después del cuerpo
y el paso como múltiplo auto (no exacto: con exacto la imagen se
cortaría). **Saltos de página explícitos** (`Bloque::SaltoPagina`,
`<w:br w:type="page"/>`): si una página quedó con mucho hueco abajo
(más de 50 pt por debajo de la página más llena) y la siguiente
empieza con un párrafo, en el PDF había un salto de página, no un
corte natural; no se pone tras la portada ni si la página termina en
cambio de sección. El reporte del CLI lista el interlineado medido
del cuerpo, el espacio después y los saltos detectados.

**Verificado**: el sintético sale en 3 páginas en LibreOffice con los
cortes del original (pág. 1 hasta el párrafo 3 de relleno, pág. 2 con
los párrafos 4–6, pág. 3 con "Segunda página"), y el conejillo de
indias sigue en 4 páginas (Letter vertical, portada a sangre, pág. 2
cortando en 11:50–12:00, 4 tablas/29 filas, enlace de Zoom,
Montserrat, 1.22× en celdas); además su pág. 3 ahora termina en la
conferencia de clausura y "Mesa de trabajo" abre la pág. 4, como en
el PDF original (en la v0.3 el título y la intro se colaban al final
de la pág. 3). El lado Word a PDF no se tocó y sigue en 6 páginas.
El logo del encabezado (rectángulo azul oscuro con "NWISH" blanco,
arriba a la izquierda) es el logo real del documento: se verificó
píxel a píxel contra el PDF original y está anclado detrás del texto
en su posición y tamaño.

Todavía no (PDF a Word): gráficos nativos de Word (su imagen de
respaldo sí se convierte si existe), formas básicas y SmartArt
(no se dibujan: quedan fuera, con aviso), texto en columnas de más
de 2, notas al pie que empiezan en otra página, tablas sin ningún
borde dibujado (se detectan por hueco vertical, como en la v0.1),
imágenes con filtros JPX/CCITT/JBIG2 (quedan anotadas, no fallan),
ni incrustación de la fuente en el .docx: las fuentes incrustadas
del PDF son subconjuntos con el cmap incompleto (la Montserrat
Bold del simposio no mapea W, N, w, K, U, Z ni `-`; la Italic solo
mapea 34 de 81 caracteres del documento), así que incrustarlas
dejaría huecos en Word; además LibreOffice no verifica fuentes
incrustadas. Queda pendiente hasta tener la fuente completa. De la
v0.3: fondos distintos por página (hoy solo cabe un membrete común
en el encabezado; un fondo de una sola página que no sea el primero
se descarta con aviso), orden de lectura en páginas con /Rotate
90/270 sin etiquetar (con estructura etiquetada viene del árbol
desde la v0.14; sin ella el texto se extrae en el espacio sin girar)
y la imagen de fondo cuando el encabezado se
reparte entre secciones de distinto tamaño (hoy se dibuja al tamaño
de la página donde se encontró).

## Alcance de la v0.5 (PDF a Word: tablas densas y fidelidad del reporte de calificaciones)

**Problema**: el reporte de calificaciones (tabla de 21 filas × 6
columnas + tablita de firmas 1×2, sin sombreado) salía como tabla de
2 filas × 12 columnas con los datos revueltos, la tablita de firmas
degradada a texto, un sombreado azul claro D9E2F3 inventado,
interlineado 1.08× en vez de sencillo y el espaciado perdido. Causas
medidas: el cambio de fila se detectaba con 1.6× el tamaño de fuente
pero el paso real es 14.25 pt; los bordes de celda dibujados uno por
uno se rechazaban porque cada borde cubre solo ~9% del ancho de la
tabla; los encabezados centrados creaban columnas fantasma.

**Corrección**: filas delimitadas por la cobertura conjunta de los
bordes dibujados por renglón (≥40% del ancho de la tabla) y por el
paso real medido entre renglones; columnas por los bordes verticales
dibujados (o por los inicios de segmento con fronteras a mitad de
camino entre columnas) y cada segmento asignado a su columna por su
inicio; anchos de columna medidos de los bordes dibujados (72.8 /
176.3 / 72.8 / 72.8 / 72.8 / 72.8 pt frente a 71.0 / 172.4 / 71.0 /
71.0 / 71.0 / 71.0 del original). **Sombreado solo con relleno real**:
el motor registra los rectángulos rellenos del PDF y solo entonces
escribe `w:shd` (el simposio conserva su azul 2C3E50 y sus filas
ECEFF1; el reporte sale sin sombreado). **Negrita sintética**: el PDF
solo incrusta Arimo-Regular dos veces y la negrita está "pintada"
engrosando las letras (el /StemV de la fuente es mayor: 76 frente a
46); se detecta por familia + StemV y se escribe `w:b` (también se
registra el modo de renderizado 2 como señal adicional).
**Centrado, márgenes y espaciado medidos**: párrafos centrados por su
posición en la página (`w:jc`); márgenes inferidos del área de texto
del PDF (42.5 pt arriba/abajo, 36 pt a los lados en el reporte,
exactos como el original; con tope de 72 pt arriba/abajo porque la
medición incluye el espacio sobre la primera línea); espacio "antes"
y "después" de cada párrafo medidos del hueco real con el paso
medido del cuerpo (el reporte: 0 / 6 / 2 / 8 / 8 pt exactos y 14 pt
antes de la fecha; queda 1 pt de residuo en el después de la fecha,
17 frente a 18). **Espacios múltiples** conservados (se estiman por
el ancho del hueco); **líneas envueltas dentro de una celda** unidas
con espacio ("ET. NAT. Y SOC." en un solo párrafo); **párrafo vacío
final** tras la última tabla conservado. **Fila de encabezado con
`w:keepNext`**: el encabezado de una tabla no queda huérfano solo al
pie de una página; baja con la primera fila de datos a la siguiente.
**Verificado celda por celda contra el Word original**: tabla 21×6
con 1 sola celda distinta de 126 (el PDF dice "SAB. PEN. CIENT." y
el Word "SAB. PEN. MAT.": los archivos de origen no coinciden, no
es error del motor); firmas 1×2 sin diferencias; 7 párrafos; sin
sombreado; sencillo (línea 240); fuente Arimo; render en LibreOffice:
1 página Letter, igual al original. Regresión: el conejillo de
indias sigue en 4 tablas/29 filas, 4 páginas Letter, portada a
sangre, pág. 2 cortando en 11:50–12:00, "Mesa de trabajo" abriendo
la pág. 4, enlace de Zoom (verificado con Montserrat instalada; sin
ella la fuente sustituta de LibreOffice ensancha las celdas y la
tabla 16×3 se derrama a 5 páginas); el sintético horizontal sigue en
3 páginas A4 apaisado. El lado Word a PDF no se tocó y sigue en 7
páginas.

Todavía no (PDF a Word): orden de lectura en páginas giradas
(/Rotate) — se respeta el tamaño y la orientación, pero el orden
de lectura es aproximado; tablas sin bordes con columnas muy
estrechas (los anchos se estiman por los extremos del texto).

## Alcance de la v0.6 (PDF a Word: subrayado, tachado, degradados, anchos exactos, título, imágenes, fondos, tablas sin bordes, aviso de escaneado)

**Subrayado y tachado**: el PDF no guarda el subrayado como
atributo del texto, lo dibuja como línea o rectángulo fino debajo
(LibreOffice: trazo de 0.6 pt a 1.4 pt bajo la base; Skia/Chrome:
rectángulo relleno de ~0.88 pt a 1.2 pt bajo la base) o cruzando el
texto (tachado: línea a 3.2 pt sobre la base en texto de 11 pt). El
motor registra las líneas finas horizontales (rectángulos de 0.3–2
pt de alto y ≥8 pt de ancho, y trazos horizontales de ≥8 pt) con su
color de trazo y grosor, y empareja cada una con el fragmento
encima: subrayado si pasa 0–2.5 pt bajo la base, tachado si cruza
entre 0.2× y 0.65× el tamaño sobre la base, con solape en x mayor
al 50% y sin que la línea sea más larga que 1.4× el grupo de texto.
Los bordes de tabla no se confunden con subrayados: están ~4 pt
bajo la base y cruzan toda la celda. Se escribe `w:u` y `w:strike`.
Verificado: el test de formatos muestra "Texto subrayado" con
`u=True`, "Texto tachado" con `strike=True` y "Negrita y subrayado
juntos" con ambos; el reporte de calificaciones subraya el título
y los datos (JOSEFA ORTIZ DE DOMINGUEZ, 20DPR3320P, 2026-2027,
4 "A") con 0 subrayados dentro de las tablas.

**Degradados**: el PDF pinta los degradados con shading (axial o
radial) recortado por un rectángulo, no como color de fondo. El
motor lee el shading (funciones tipo 2/3/0) y los patrones de
shading, y aproxima el fondo con el color dominante (el punto medio
de la función): se escribe como sombreado del párrafo o de la
celda (`w:shd`) y se anota en el reporte. Verificado: párrafo con
degradado amarillo→naranja sale con sombreado FFBF66 y la celda A1
de la tabla 2×2 con 99BFF2 (los dos puntos medios esperados); el
párrafo normal queda sin sombreado.

**Anchos de columna exactos**: la desviación del ~2.4% en el
reporte (1455/3527 frente a 1421/3448 twips del Word original)
resultó ser del PDF, no del motor: la tabla del PDF es realmente
más ancha que la del Word que se mandó (igual que la fecha y el
"SAB. PEN. CIENT.", el PDF viene de otra versión del documento).
En el conejillo de indias sí había un error real: cada borde
vertical se dibuja como 2–3 trazos paralelos (el borde de celda y
el de tabla a 0.5 pt, más los bordes del rectángulo de relleno del
encabezado ~5.5 pt dentro) y el motor se quedaba con el primero.
Ahora cada racimo de trazos (huecos ≤6 pt) se representa por la x
con mayor cobertura vertical dentro de la tabla (el borde real
cruza todas las filas; el del relleno solo el encabezado).
Verificado: las rejillas del simposio salen exactas contra los
bordes reales del PDF ([117.8, 345.1], [67.0, 291.1, 110.0],
[24.1, 171.1, 273.1] pt); el reporte no cambia ([1455, 3527,
1455×4]).

**Fila de título combinada como fila real de tabla**: la última
línea de texto antes de una tabla se retiene como candidata si es
un solo segmento, sin enlace, y empieza cerca de la línea ancla;
se acepta como título si el hueco con la primera fila es ≥8 pt y
≤1.6× el paso de fila y su tamaño es ≥1.3× el de la primera fila.
El título se escribe como primera fila de la tabla con `gridSpan`
a todas las columnas, sin bordes y con margen inferior de 9 pt
(para reproducir el hueco con la línea superior de la tabla), con
`keepNext` y sin `tblHeader` (el encabezado real lo conserva).
Verificado: la tabla 0 del simposio tiene 4 filas (antes 3), la
primera es "Conferencias magistrales del Simposio" con gridSpan=2;
"Programa general" y "Mesa de trabajo" no se tragan (hay texto
entre medias) y la fecha del reporte tampoco (empieza lejos de la
tabla).

**Más formatos de imagen**: JPX (JPEG 2000, con jpeg2k), CCITT
(fax grupo 3/4, con hayro-ccitt, respetando BlackIs1 y los
parámetros K/Columnas/Filas) y JBIG2 (con hayro-jbig2, segmentos
empotados o archivo con globales). Verificado píxel a píxel contra
Ghostscript: CCITT (también con BlackIs1=true), JBIG2 y JPX (rojo
y azul exactos, fondo blanco). Costo: el binario release pasa de
4.4 MB a 7.9 MB (6.5 MB sin símbolos), casi todo por el códec
JPEG 2000 (openjp2).

**Fondos distintos por página**: antes el fondo común se aplicaba
a todo el documento; ahora cada página registra su propio fondo y
un cambio de fondo (además del cambio de tamaño) abre una sección
nueva con su propio encabezado (`header1.xml`, `header2.xml`…).
Verificado: un PDF de 3 páginas con fondo rojo en la 1, azul en
la 2 y sin fondo en la 3 sale con 3 secciones y cada encabezado
apuntando a su imagen; render en LibreOffice: esquinas
(255,220,220), (220,230,255) y (255,255,255). El conejillo de
indias no cambia (un solo fondo común).

**Orden de lectura en páginas giradas (/Rotate)**: verificado sin
cambios: el PDF girado 90/270 convierte con el mismo orden de
párrafos (13/13, idénticos) que el mismo documento sin girar y que
el orden de pdftotext. El reporte ya avisaba que el orden es
aproximado en páginas giradas.

**Tablas sin bordes**: la detección por huecos/alineación fallaba
cuando la fuente del PDF no trae /Widths: cada carácter se medía
como 1000 milésimas de em (el ancho por defecto), así que "Ana
María López" medía 165 pt y se fusionaba con la columna siguiente
("34" terminaba dentro de la celda del nombre). Ahora las fuentes
de los 14 tipos estándar usan sus anchos AFM reales cuando el PDF
no trae /Widths (o lo trae incompleto; los /Widths del PDF mandan
siempre). Verificado: tabla 3×4 sin bordes con texto envuelto,
celda vacía y fila de un solo segmento sale con las 3 columnas
correctas (los valores 34 y 41 en su columna, la celda vacía
conservada, "Total a pagar" como fila); la tabla 2×2 del test de
degradados sigue en 2×2. Nota: una celda cuyo texto envuelto cabe
justo en la columna queda como dos párrafos (el motor solo une
las líneas cuando el texto unido desborda la celda, que es la
prueba de que en el original estaba envuelto).

**Aviso de PDF escaneado**: el reporte avisa cuando el PDF parece
escaneado (páginas sin texto seleccionable, solo imágenes) y dice
que hará falta Nwish OCR. La primera página sin texto de un
documento con texto en el resto no cuenta: es la portada diseñada
(imagen a sangre). Verificado: el escaneado de 1 página y el de
tabla avisan ("Este PDF parece escaneado… hará falta Nwish OCR");
un PDF mixto (1 página de texto + 1 escaneada) avisa "1 de 2
páginas…"; el conejillo de indias no avisa (su portada queda
exenta). **Reparación tolerante**: algunos productores (Pillow)
escriben la entrada libre de la tabla xref con generación 65536
(fuera del rango 0–65535) y lopdf rechazaba el archivo entero
("Invalid file trailer"); si la carga estricta falla, el motor
reintenta reparando solo esa entrada (misma longitud, sin tocar
nada más). Verificado: el escaneado guardado con Pillow ahora
convierte (0 párrafos, 1 imagen, aviso de escaneado).

**Versión del reporte**: el encabezado del CLI decía v0.4; ahora
dice v0.6.

**Verificación completa de la ronda**: reporte de calificaciones
(21×6 y 1×2, 127 de 128 celdas iguales al Word original — la
única distinta, "SAB. PEN. CIENT." vs "SAB. PEN. MAT.", viene así
en el PDF —, sin sombreado, línea 240, márgenes 42.5/36 exactos,
7 párrafos, 5 subrayados correctos y 0 en tablas); conejillo de
indias (4 tablas/29 filas, 4 páginas, portada a sangre, pág. 2
cortando en 11:50–12:00, "Mesa de trabajo" abriendo la pág. 4,
enlace de Zoom, Montserrat, 623 de 623 palabras de contenido
presentes — solo faltan los pies "Página 12/13/14", quitados a
propósito); sintético horizontal (3 páginas A4 apaisado con los
cortes exactos del original); test de formatos (negrita, cursiva,
color rojo FF0000, subrayado y tachado correctos); documento de
100 páginas en ~1.1 s (100 tablas, 725 filas). El lado Word → PDF
no se tocó y sigue en v0.4 (7 páginas).

## Alcance de la v0.7 (PDF a Word: relleno de celda medido, fuentes gemelas, firmas, márgenes y fecha)

**Corrección del registro**: la celda distinta de la v0.6 no venía
así en el PDF: el Word usado entonces era OTRA versión del
documento (otra fecha y "SAB. PEN. MAT." en vez de "SAB. PEN.
CIENT."). Contra el Word original verdadero, la v0.6 ya daba
128/128 celdas idénticas. Esta ronda se verificó contra ese
original verdadero.

**Relleno vertical de celda medido**: el motor escribía un
`tcMar` fijo de 40/40 dxa (2 pt arriba y abajo) que el Word
original no tiene, y la tabla salía ~106 pt más alta (paso de fila
19.15 pt en vez de 14.25). Ahora cada tabla mide su relleno real
del PDF: paso de fila medido menos altura de línea menos
antes/después, mediana por tabla, entre 0 y 12 pt; se escribe ese
valor (0 cuando es ~0) en vez de inventarlo. Verificado: el
reporte convierte con paso de fila 15.15 pt (igual que el original
renderizado en LibreOffice; ver la nota del paso más abajo), la
fecha en y=488.2 y las firmas en su sitio; el simposio mide 7.28
pt en sus tablas grandes y 2.85 pt en la pequeña.

**Fuentes gemelas métricas**: el PDF trae la fuente sustituta que
usó el exportador (Arimo por Arial, Carlito por Calibri), no la
del documento original. El motor ahora escribe la gemela métrica:
Arimo→Arial, Carlito→Calibri, Caladea→Cambria, Liberation
Serif→Times New Roman, Liberation Sans→Arial; además normaliza el
sufijo "MT" (ArialMT y Arial-BoldMT → Arial). El reporte anota
cada sustitución ("ArialMT -> Arial"). Verificado: el convertido
declara Arial en TODOS los runs (párrafos y celdas) tanto desde el
PDF de LibreOffice (Arimo) como desde el de Word (ArialMT);
Montserrat sigue intacta en el simposio.

**Tabla de firmas**: el PDF exportado por Word confundía las
firmas con una nota al pie (hueco de 66 pt antes de los nombres,
letras de 11 pt al final de la página) y la tabla 1×2 salía rota
(celda vacía, solo "ATENTAMENTE", nombres como párrafo aparte).
La regla de notas al pie ahora exige además que los fragmentos
bajo el hueco sean ≤0.9× el tamaño mediano del cuerpo, y la
detección de dos columnas calcula los anchos por la distancia
entre los centros de columna (270.1 pt), no por la extensión del
texto. Verificado: la tabla de firmas sale 1×2 con el texto
completo en cada celda, idéntica a la del original verdadero
(rejilla [5404, 5404] contra [5400, 5400] del original), sin aviso
de nota al pie.

**Márgenes con tabla desbordada**: la tabla principal es más ancha
que el área de texto (572.85 pt) y Word la centra en la página
(empieza en x≈19.5), así que el motor infería márgenes de 19.5/19
en vez de 36/36. Ahora, si una tabla de firmas (sin bordes, 1
fila, 2 columnas iguales) abarca casi todo el ancho y el área
inferida es más ancha que ella, los laterales se corrigen a
(página − ancho de firmas) / 2. Verificado: 36/36 en el PDF de
Word (antes 19.5/19) y 42.5/36 exactos en el de LibreOffice;
arriba/abajo quedan en 43.0 contra 42.5 (0.5 pt, por la posición
del primer párrafo en el PDF de Word).

**Fecha (antes/después)**: el párrafo de la fecha quedaba en
antes 14.5 / después 17.0 contra 14.0 / 18.0 del original. El
redondeo ahora lleva al entero más cercano (empate al par: 14.5
→ 14) y el después antes de una tabla se corrige con el relleno
medido de esa tabla (antes se restaba 1.0 pt fijo; solo en
párrafos normales, porque en los títulos la fórmula ya era
correcta: el título del reporte da 8.0 en los dos PDF).
Verificado: fecha 14.0 / 18.0 exactos en los dos PDF, título en
8.0.

**Nota sobre el paso de fila**: el "14.25 pt" es el paso del PDF
exportado por LibreOffice. El PDF exportado por Word mide 15.16
pt y el Word original renderizado en LibreOffice 15.15 pt: el
objetivo correcto del convertido es 15.15, que es lo que da.
**Nota sobre el grid**: el convertido sigue copiando lo que el
PDF muestra, no lo que declara el Word: desde el PDF de
LibreOffice el grid es [1455, 3527, 1455×4] (540.1 pt, la
exportación apretó la tabla) y desde el de Word [1546, 3742,
1545, 1541, 1546, 1545] (≈ el original [1543, 3742, 1543×4]);
en ambos casos NOMBRE cae en x=114.1 como en el original.

**Versión del reporte**: el encabezado del CLI decía v0.6; ahora
dice v0.7. El binario release queda en 8.0 MB (6.5 MB sin
símbolos).

**Verificación completa de la ronda**: reporte de calificaciones
desde el PDF de Word Y desde el de LibreOffice: 128/128 celdas
idénticas al Word original verdadero, tabla de firmas 1×2
intacta, márgenes 42.5/36 (43.0 arriba/abajo en el PDF de Word),
Arial en todos los runs, 5 subrayados, fecha 14/18, título 8.0,
1 página, texto idéntico; conejillo de indias (4 tablas/29 filas,
4 páginas, "Mesa de trabajo" abriendo la pág. 4, enlace de Zoom,
Montserrat, 623 de 623 palabras — con la salvedad del corte de la
pág. 2 en el render de LibreOffice: termina en 11:35–11:50 y la
fila 11:50–12:00 pasa a la pág. 3, porque LibreOffice añade
~0.5 pt por fila por los bordes de tabla; el relleno medido
(7.28 pt) es el correcto en Word y no se maquilló para
LibreOffice); sintético horizontal (3 páginas A4 apaisado con los
cortes exactos del original). El lado Word → PDF no se tocó y
sigue en v0.4 (7 páginas).

## Alcance de la v0.19 (PDF a Word: caso real — un libro entero con /Contents indirecto, huecos verticales medidos alrededor de imágenes, guarda de contenido legible)

**Problema**: el usuario subió un libro real, "Un viaje al
Cosmos" (230 páginas, 57.772 palabras), y la conversión solo
sacó la página 1 (197 palabras): 229 páginas salían vacías.
Causa: el PDF tiene 230 objetos `/Type/Page`; solo la página 1
trae `/Contents` como array en línea, y las otras 229 lo traen
como **referencia indirecta a un array** (p. ej. pág. 2, obj 1:
`/Contents 3552 0 R`, y el obj 3552 es `[ 3550 0 R 3 0 R 3551 0
R ]`). Los streams sí traen texto, pero `get_page_contents()`
de lopdf 0.31 empuja la referencia como si fuera un id de
stream sin comprobar si el objeto referenciado es un array, así
que `contenido_pagina` fallaba en silencio con `as_stream()` y
la página salía vacía. Además, la portada de evolución seguía
~83 pt más comprimida que el original (título, imagen y autor
pegados), y nada avisaba cuando una conversión salía con la
mayoría de las páginas vacías.

**/Contents indirecto a un array (`pdf_entrada.rs`)**:
`contenido_pagina()` ya no usa `get_page_contents()` de lopdf;
resuelve `/Contents` a mano con la nueva
`recolectar_streams_contents()`: referencia directa a stream,
array en línea, referencia indirecta a un array, y arrays
mixtos o anidados (un elemento del array puede ser a su vez
una referencia a otro array; recursión con tope de profundidad
4). Verificado con sintético de 2 páginas (pág. 2 con
`/Contents` indirecto a array): **4 = 4** palabras. Caso real:
"Un viaje al Cosmos" pasa de 197 palabras a **57.398 en el
Word** (57.522 en el PDF), 228 tablas, 336 imágenes, 0,57 s.
Comparación palabra por palabra (solo nodos `<w:t>` vs
pdftotext -layout): PDF 57.772 vs Word 57.657 — faltan 187
(114 números, 52 palabras, 21 de puntuación; casi todos
numeritos sueltos, guiones partidos como "coordi-" y tokens
pegados como "COLECCIÓNDIVULGACIÓN") y "sobran" 72, todos
artefactos de tokenización; **0 contenido inventado**.
Lección reaprendida y anotada: contar con python-docx
(párrafos + celdas) infla el total (74.381 en el primer intento)
porque vuelve a contar celdas; **siempre comparar con nodos
`<w:t>`**.

**Guarda de contenido legible (`pdf_a_word.rs`)**: después de
la reconstrucción, si el PDF declara N ≥ 2 páginas y menos de
la mitad aporta contenido legible (fragmento de texto no vacío
o imagen), el reporte empuja un aviso en grande: "¡ATENCIÓN!
Solo X de N páginas aportaron contenido legible (texto o
imagen): la mayoría de las páginas salió vacía. Revisa el
documento Word antes de usarlo: puede que falte gran parte del
contenido del PDF original." Las páginas escaneadas cuentan
como contenido (traen imagen), así que un libro escaneado no
dispara el aviso; el cifrado sin contraseña queda excluido.
Verificado con sintético de 4 páginas (solo la 1ª con texto):
**5 = 5** palabras y el aviso "Solo 1 de 4 páginas...".

**Huecos verticales alrededor de imágenes
(`reconstruccion.rs`, `docx_salida.rs`)**: el título de la
portada quedaba como último párrafo de su lote (su "después"
no se medía: el lote termina en la imagen) y el autor abría el
lote siguiente con "antes" 0. Ahora un post-pase,
`espaciado_alrededor_imagenes()`, recorre los bloques ya
ordenados de cada página y escribe el hueco medido como espacio
antes: párrafo→imagen (hueco = y0_imagen − última base −
descenso 0,212×), tabla→imagen (fondo estimado de la última
fila con paso de celda 1,2×) e imagen→párrafo (hueco = primera
base − fondo de la imagen − ascenso 0,905×). Solo si el destino
no trae ya un antes medido y el hueco es positivo. Para eso,
`Bloque::Parrafo` gana `fin: (f32, f32)` (última baseline y su
tamaño; lo fija `parrafo_de_lineas` desde la última línea) y
`Bloque::Imagen`/`FilaImagenes` ganan `espacio_antes_pt`, que
el escritor emite como `w:before` en el párrafo de la imagen
(también cuando `paso_cuerpo` es 0, como en las diapositivas).
`redondear_espaciado` se refactoriza con tope parametrizable y
nace `redondear_espaciado_amplio` (tope 72 pt): los huecos
reales de portada son de 40–60 pt y el tope de 30 pt los
recortaba. Las notas sin referencia van en su y real en vez de
`f32::INFINITY` (insertadas ordenadas, para que el post-pase
las vea en su sitio). Verificado en el render (pdftohtml -xml,
pt): portada original título 127..167, imagen 222..458, autor
493..517; convertido v0.18 título 102..144, imagen 167..384,
autor 412..433; **convertido v0.19 título 98..157, imagen
218..454, autor en la pág. 2** — la imagen queda a 4 pt del
original (antes a 55 pt) con antes 55 pt y el autor con antes
31 pt. Advertencia honesta: en LibreOffice el autor se derrama
a la página 2 (27 pp en vez de 26) porque esta VM sustituye
Calibri por Noto Sans (interlineado 1,36× frente a 1,22×) y el
autor es de 24 pt; en Word con Calibri instalada cabe (514
frente a 517 pt de área útil). Los diagnósticos con el .docx
editado a mano (footer 720→0, after=0, before 31→20 pt) lo
confirmaron como artefacto de la sustitución de fuente, no de
la medición: con before 20 pt el autor vuelve a la pág. 1
(26 pp).

**Tablas en páginas giradas (investigado, queda como
límite)**: reproducido con sintético (tabla 2×3 con bordes en
dos páginas, una sin girar y una con `/Rotate 90`): **12 = 12**
palabras, 1 tabla (solo la sin girar); la girada se degrada a
párrafos con el orden de lectura correcto en el espacio de
visualización. Causa diagnosticada: `girar_pagina_a_visual`
rota bien las reglas (la tabla transpuesta queda con sus 4
reglas verticales y 3 horizontales alineadas con el texto),
pero `region_a_tabla` fusiona los segmentos porque los anchos
de fragmento (`f.ancho`, la longitud de la cadena) solapan las
columnas transpuestas (p. ej. "Luis" 605..630, "Ana" 625..650,
"Nombre" 645..685 en el espacio de visualización): con un solo
segmento por línea, `usadas.len() < 2` y no hay tabla.
Arreglarlo exige rehacer la geometría del detector para texto
girado (anchos, umbral de hueco de 10 pt, intervalos de
columna) y no es un cambio seguro en esta ronda: podría romper
las tablas sin girar (calificaciones, simposio). WMode +
`/Rotate` sigue como límite sin reproducir (un sintético WMode
exige fuente CID con /W2, sin generador a mano).

**Truncado sin `endstream` (investigado, queda como límite)**:
un PDF cortado a mitad de stream sigue sin ser reparable de
forma segura (no hay fin fiable del stream; aceptar contenido
parcial arriesga corrupción silenciosa). Verificado: error
limpio "reparación completa sin páginas", rc=1, sin .docx y
sin pánico.

**Hallazgo honesto del libro (queda como límite)**: el 71% de
las palabras del Cosmos (41.199 de 57.657) queda dentro de 228
tablas de 2 columnas que en realidad son el texto del artículo
a 2 columnas: sin bordes dibujados, el detector por alineación
no distingue una tabla sin bordes de dos columnas de texto
corrido (cada par de renglones comparte la misma y). El
contenido está entero y en orden, pero en LibreOffice el libro
renderiza en 632 páginas frente a 230 del original — en parte
por las tablas con `cantSplit` y en parte porque Frutiger no
está instalada y se sustituye por Noto Sans, más ancha.
Próxima ronda: distinguir columnas de tablas sin bordes por el
flujo de lectura.

**Corpus**: KillerPDF **92 limpio / 108 avisos / 110 falla**
(v0.18: 92/108/110) — **0 cambios de clase**. py-pdf
**17/23/1** (v0.18: 17/23/1) — **0 cambios de clase**. 0
pánicos/cuelgues. Tiempo: 7,9 s de conversión en KillerPDF
(7,5 s en v0.18); 4,6 s en py-pdf (4,3 s en v0.18).

**Regresiones**: calificaciones **128/128 celdas idénticas** al
Word original verdadero (126 de la tabla de notas + 2 de la de
firmas, idénticas), 5/5 subrayados, Arial, verificación 252 =
252; simposio 4 tablas [4,9,16,5], verificación 603 = 603, 1
H1 / 2 H2 / 1 H3, idioma es-MX; evolución 66 títulos Heading
1, 2 formas nativas, 2 dibujos rasterizados, sin TOC, enlace
YouTube intacto, 14 media, 27 numPr; 004 LaTeX **2.603 =
2.603**; DOCX→PDF **7 páginas**. Comparación palabra por
palabra (solo nodos `<w:t>` vs pdftotext -layout): simposio PDF
612 vs docx 607 — faltan solo las 6 palabras de pie "Página
12/13/14" quitadas a propósito y "Sala:" partida en dos
corridas; 0 inventadas. Evolución PDF 698 vs docx 678 — faltan
solo las palabras con ":" partidas en dos corridas y los
numeritos que ahora son numeración real (numPr); 0 inventadas.
GeoTopo: PDF 30.256, Word 31.956 (+1.700; idéntico a v0.17 y
v0.18), 263 tablas, 4.559 imágenes, 2,1 s. 2501.02747v1: 10.095
en el PDF, 10.522 en el Word (+427; idéntico a v0.18), 47
tablas. Render LO: simposio 5 pp, evolución 27 pp (26 en
v0.18: el derrame de la portada, artefacto de la sustitución
de fuente), calificaciones 1 p.

**Generador sintético**: `prueba/generar_prueba_v019.py` (3
PDFs: contents-indirecto 4 = 4, guardia-vacio 5 = 5 con el
aviso, tabla-girada 12 = 12 con 1 tabla; todos verifican
exactos).

**Versión del reporte**: el encabezado del CLI dice v0.19. El
binario release queda en **8.910.464 B**: +7.144 B sobre la
v0.18 (+0,1%), sin dependencias nuevas; stripped 7.268.848 B
(lo que iría en la app). Código: 27.465 líneas, ~1,1 MB.
Límites que quedan: texto en 2 columnas detectado como tabla;
tablas en páginas giradas se degradan a párrafos; WMode +
`/Rotate` combinados puede ordenarse mal; AES-256 (límite
duro); archivo truncado en mitad del stream (sin `endstream`)
no reparable; contraseñas de los 4 cifrados del corpus
desconocidas.

## Alcance de la v0.20 (PDF a Word: el libro se ve bien — azul inventado, cantSplit y texto en 2 columnas)

**Problema**: el usuario abrió el Cosmos convertido en su
teléfono (video) y el documento se veía mal: 610 páginas en
vez de 230, huecos blancos enormes, títulos repetidos y
rectángulos azules gigantes. Las palabras estaban todas
(57.657 de 57.772, 0 inventadas), pero la estructura no. Tres
causas medidas en el XML del .docx: **1.078 sombreados con
fill="0048E0"** (azul fuerte) en celdas de tabla, **3.106 veces
cantSplit** (filas que no se pueden partir entre páginas) y
**228 tablas de 2 columnas** que en realidad son texto corrido
a 2 columnas (el 71% de las palabras del libro).

**Azul inventado (`reconstruccion.rs`)**: el motor pintaba de
azul cada celda que solapaba un rectángulo azul del PDF. La
causa raíz medida: 0 degradados en el libro y 204 rectángulos
azules sólidos reales (laterales de figura y bandas de
capítulo); de las 1.078 celdas azules, 918 estaban vacías, 104
llevaban texto de cuerpo negro y solo 56 eran leyendas blancas.
Nueva regla, `fondo_valido_para_texto`: nunca se sombrea una
celda vacía, y solo se sombrea si el texto contrasta con el
relleno (WCAG ≥ 4,5; blanco sobre 0048E0 = 7,0, negro sobre
0048E0 = 3,0). El sombreado se decide en la reconstrucción
(con el color real de cada corrida) y se guarda en
`Celda.sombreado`. Verificado: celdas azules **1.078 → 74**
(73 con texto blanco = leyendas correctas, 1 mixta, **0
vacías, 0 con texto negro**). Sintético sombreado-celda: solo
las 2 leyendas blancas llevan el azul; la celda negra y la
vacía, no (**27 = 27** palabras).

**cantSplit (`docx_salida.rs`)**: `xml_fila` recibe ahora
`con_bordes` y el alto de la fila en puntos, y `xml_tabla`
recibe las medidas de fila. cantSplit solo va en filas de
título/encabezado y en filas cortas (≤100 pt) de tablas con
bordes reales; nunca en las tablas detectadas por alineación
ni en filas altas. Verificado: **3.106 → 73** en el libro
(solo título/encabezado y filas cortas de tablas con bordes).

**Texto en 2 columnas → párrafos (`reconstruccion.rs`)**:
nuevo `enum DestinoRegion {Tabla, Columnas, Ninguna}` y
`texto_en_columnas`, con la métrica de continuación de frase:
por cada par de renglones seguidos dentro de una columna se
cuenta si la frase continúa (el renglón anterior no termina
en punto y el siguiente no empieza en mayúscula ni en número)
y se divide por el número de pares. El Cosmos da 0,74–1,00;
el simposio y las calificaciones, 0,00. Umbral 0,5 global y
0,4 por columna principal; la región necesita ≥6 pares y ≥8
líneas; 2 columnas principales + una 3.ª opcional de poco
soporte (las leyendas de figura que quedan a un lado). El
brazo `Columnas` del call site emite las líneas como párrafos
(`lineas_de_columna`, en orden de lectura: columna izquierda
y luego derecha) y el reporte cuenta las regiones
(`columnas_texto`). Verificado: **136 regiones** convertidas;
tablas **228 → 95** (666 filas frente a 2.950), `tblHeader`
147 → 44; las palabras no se mueven (**57.653 frente a
57.772, 99,67%**). Sintético dos-columnas: **0 tablas, 93 =
93** palabras, orden de lectura izquierda y luego derecha.
Sintético tabla-real (con bordes dibujados): sigue siendo
tabla, 4 filas, **12 = 12**, cantSplit intacto.

**Títulos repetidos (verificado, no es texto inventado)**:
"Un viaje al Cosmos" aparece 6 veces en el cuerpo del .docx,
las mismas 6 que en el PDF original (portada, portada
interior, cabecera de la pág. 1 y mención en el texto). La
repetición visual venía de la estructura (portada repartida
en celdas + encabezado + bandas azules), no de contenido
inventado; al arreglar los tres puntos, la portada ya no se
repite en la vista.

**Páginas en LibreOffice (medido, con el límite honesto)**:
el libro pasa de **632 a 566 páginas** (de 610 en el teléfono
del usuario a 566 en esta VM). Copia sin los 229 saltos de
página explícitos del PDF: **494 páginas**. El resto del
hueco hasta 230 no es del motor: sustitución de fuente en
esta VM (Frutiger→Noto Sans, más ancha), los 229 saltos
explícitos que amplifican el derrame en LO, y las tablas
figura/leyenda que renderizan como bandas azules (p. ej. LO
p28). 287 páginas LO con 0 palabras (solo imagen o en
blanco). Portada rota en LO (pp. 1–2 en blanco, preexistente
en v0.19, no regresión). 496 párrafos con texto blanco sin
fondo (529 en v0.19, preexistente). Quedan 95 tablas (reales
+ figura/leyenda). En Word con la fuente real el resultado
debe ser mejor que en LO; el usuario lo abre en su teléfono.

**Corpus**: KillerPDF **92 limpio / 108 avisos / 110 falla**
(v0.19: 92/108/110) — **0 cambios de clase**. py-pdf
**17/23/1** (v0.19: 17/23/1) — **0 cambios de clase**. 0
pánicos/cuelgues. Tiempo: 7,9 s de conversión en KillerPDF
(7,9 s en v0.19); 4,5 s en py-pdf (4,6 s en v0.19).

**Regresiones**: calificaciones **128/128 celdas idénticas**
al Word original verdadero, 5/5 subrayados, Arial,
verificación 252 = 252; simposio 4 tablas [4,9,16,5],
verificación 603 = 603, 1 H1 / 2 H2 / 1 H3, idioma es-MX;
evolución 66 títulos Heading 1, 2 formas nativas, 2 dibujos
rasterizados, sin TOC, enlace YouTube intacto, 14 media, 27
numPr; 004 LaTeX **2.603 = 2.603**; DOCX→PDF **7 páginas**.
Comparación palabra por palabra del libro (solo nodos `<w:t>`
vs pdftotext -layout): PDF 57.772 vs Word 57.653 — faltan 192
y "sobran" 73, todos artefactos de tokenización (números
sueltos, guiones partidos, tokens pegados como
"COLECCIÓNDIVULGACIÓN"); **0 contenido inventado**.
Similitud por documento (flujo de entrega v0.20, método
`<w:t>` vs pdftotext -layout, similitud por intersección de
multiconjunto): simposio 98,86% (PDF 612, Word 607; faltan 7
— los 6 pies "Página 12/13/14" quitados a propósito y "Sala:"
partida en dos corridas — de más 2), evolución 95,13% (PDF
698, Word 678; faltan 34 — los numeritos sueltos que ahora
son numeración real y las palabras con ":" partidas en dos
corridas — de más 14), calificaciones 98,41% (PDF 252, Word
256; 128/128 celdas idénticas es la medida autorizada; las 4
de más son tokens partidos), Cosmos 99,67% (PDF 57.772, Word
57.653; faltan 192 y de más 73, todos artefactos de
tokenización). GeoTopo y 2501 sin cambios respecto a v0.19.

**Generador sintético**: `prueba/generar_prueba_v020.py` (3
PDFs: sombreado-celda 27 = 27 con solo 2 celdas azules,
dos-columnas 93 = 93 con 0 tablas, tabla-real 12 = 12 con 1
tabla; todos verifican exactos).

**Versión del reporte**: el encabezado del CLI dice v0.20. El
binario release queda en **8.940.368 B**: +29.904 B sobre la
v0.19 (+0,3%), sin dependencias nuevas. Código: 27.804
líneas. Límites que quedan: tablas en páginas giradas se
degradan a párrafos; WMode + `/Rotate` combinados puede
ordenarse mal; AES-256 (límite duro); archivo truncado en
mitad del stream (sin `endstream`) no reparable; las 95
tablas restantes del libro (reales + figura/leyenda); la
portada rota en LibreOffice (preexistente); Word real sin
verificar.

## Alcance de la v0.33 (PDF a Word: orden de lectura e imposición — la v0.33 del análisis de Gemini, más la portada del Cosmos con su imposición real)

**Problema**: el análisis de Gemini sobre la v0.31 confirmó dos
defectos de orden y de portada. (1) En evolución, el árbol de
estructura del PDF pone el título después del cuerpo y el motor lo
seguía: diapositiva 11 con «ÓRGANO ANÁLOGO» tras su descripción
(mezclando los bloques homólogo y análogo) y diapositiva 19 con
«TIPOS DE SELECCIÓN NATURAL» debajo de la lista. (2) La portada del
Cosmos no es un pliego ancho: su MediaBox es 612×792 (Carta
vertical) y las dos tapas están impuestas lado a lado en una franja
horizontal en medio de la página, con blanco arriba y abajo y el
lomo entre ellas — la capacidad de partir pliegos de la v0.32 no se
disparaba porque la página no es ancha.

**Qué cambia**:

1. **Promoción de títulos** (`reconstruccion.rs`,
   `agrupar_lineas`): cuando el orden de estructura desplaza un
   título, la línea-título sube antes de las líneas que están
   geométricamente debajo y en su misma columna (las x se solapan;
   en dos columnas no se mueve nada). Una línea es título si todos
   sus fragmentos tienen rol H1/H2/H3/Titulo, o si comparten un
   tamaño mayor que la mediana de la página (igual al de un título
   por rol de la misma página, ±0,5 pt, o ≥ 1,4× la mediana), con
   ≤ 8 palabras y rol Parrafo/Otro (nunca Caption/Figura/Tabla/
   Lista). El segundo criterio hizo falta porque PowerPoint pone rol
   Parrafo al segundo título de la diapositiva 11 («ÓRGANO ANÁLOGO»,
   36 pt, igual que «HOMÓLOGO» que sí es H1). En el .docx, la
   diapositiva 11 queda [32] «ÓRGANO HOMÓLOGO» / [33] descripción /
   [34] «(Evolución Divergente)» / [35] «ÓRGANO ANÁLOGO» / [36]
   descripción / [37] «(Evolución Convergente)», y la 19 queda [65]
   «TIPOS DE SELECCIÓN NATURAL» / [66] direccional / [67]
   estabilizante / [68] disruptiva; el render de LibreOffice lo
   confirma en ambas. La verificación de evolución no baja (694 en
   el PDF, 671 en el Word).
2. **Detección y partición de imposición** (`reconstruccion.rs`,
   `detectar_imposicion` + `partir_imposicion` +
   `expandir_imposiciones`, `pdf_entrada.rs`
   `PaginaExtraida.es_panel_impuesto`): una página vertical es una
   imposición si su franja de contenido mide < 75% de la altura,
   con blanco arriba (> 4%) y abajo (> 4%), una tira vertical de
   lomo de 8–40 pt que cubre ≥ 80% de la franja (centro en el 50%
   central de la franja) con texto girado dentro (≥ 1 fragmento con
   |ángulo| > 1°), y contenido a ambos lados (≥ 2 elementos y ≥ 15%
   del ancho a cada lado). La página se parte en dos verticales con
   las coordenadas re-mapeadas (texto, imágenes, rellenos, reglas,
   dibujos y anotaciones, con 2 pt de borde blanco), el texto del
   lomo se descarta por duplicado (con aviso y contador en el
   reporte) y los dibujos que duplican un relleno que cubre el panel
   se deduplican. Medido de primera mano en la p1 del Cosmos:
   contraportada gris x ≈ −2..278 pt, lomo x ≈ 278..298 pt (tira de
   19,6 pt con 4 fragmentos girados 90° que duplican el título),
   portada con la imagen Flammarion x ≈ 298..578 pt, franja
   y ≈ 282..563 pt (35,5% de la altura), blanco arriba 35,6% y
   abajo 28,9%. Las dos mitades salen de 293,8×288,2 y 294,1×288,2
   pt con márgenes de 2 pt (márgenes por sección:
   `Bloque::CambioSeccion.margenes`), la foto Flammarion queda como
   fondo del encabezado de la portada (byte a byte la del PDF, MD5
   461b1f98…) y el texto del lomo se descarta (4 fragmentos). Las
   páginas-panel se tratan como diapositivas (dibujos anclados, sin
   detección de tablas). Verificado con un sintético propio
   (`prueba/generar_imposicion.py`: 612×792, panel gris + lomo con
   texto girado + panel azul y una página Carta normal — 1
   imposición partida, 1 fragmento de lomo descartado, 29 = 27
   palabras, 3 páginas en LibreOffice) y con el render de la
   portada: contraportada gris con su título y su texto en 1 página,
   portada con la foto y el título visibles. Dos límites honestos de
   LibreOffice: el código de barras y los logos de la contraportada
   se derraman a una página propia (los párrafos portadores de las
   formas ancladas miden ~3,5 pt en LibreOffice y no 1 pt; en Word
   con Frutiger cabe) y la foto se ve oscura en LibreOffice por su
   JPEG CMYK, no por el motor.
3. **Rectángulos blancos por página** (`reconstruccion.rs`,
   `bloque_dibujo`): el descarte se decide por página
   (`pagina_con_fondo`) y no por documento. En la v0.32 se miraba
   `doc.fondos` de todo el documento: en cuanto la portada partida
   tenía fondo, el descarte dejaba de dispararse en todas las
   páginas y ~320 rectángulos blancos del cuerpo salían como formas
   (el libro pasaba de 318 a 389 páginas en LibreOffice; ahora 327,
   con 911 dibujos en el cuerpo frente a 912 en la v0.32). Además, un
   rectángulo blanco que coincide con una imagen de la página (±2
   pt) se descarta siempre: es su respaldo (el PDF dibuja primero el
   rectángulo y la foto encima, y en el .docx la foto va al
   encabezado detrás de todo, así que conservarlo lo pondría delante
   de la foto y del texto — la portada del Cosmos salía blanca en
   LibreOffice).
4. **Márgenes sobre las páginas originales** (`reconstruccion.rs`,
   `reconstruir`): `medir_margenes` se llama sobre
   `paginas_originales`, antes de expandir pliegos e imposiciones
   (partir la portada movía el margen derecho del documento de 51 a
   52 pt; ahora vuelve a 670/1020/670/1060, igual que la v0.32).

**Verificación**: corpus KillerPDF 91/150/69, py-pdf 17/24/0 —
0 cambios de clase, 0 avisos distintos, 8 archivos solo con bytes
distintos (±1–17 B, por la promoción y los rectángulos blancos);
0 pánicos, 0 colgados, 0 .docx inválidos. Similitudes estrictas
`<w:t>` vs pdftotext: simposio 98,86% (605/612), evolución 95,13%
(664/698), calificaciones 98,41% (248/252), Cosmos 99,27% en bruto
(57.344/57.763; −13 frente a la v0.32: las 13 palabras del lomo,
duplicadas, que ahora se descartan) y ≈99,7% sin contar los folios
(campos PAGE). Texto renderizado vs renderizado: evolución 100%
(698/698), Cosmos 98,37% (era 98,36%). LibreOffice: evolución 23 pp
(igual), Cosmos 327 pp (era 318: +1 por el derrame del código de
barras, +1 por la portada partida en 2 páginas en vez de 1
apretada, el resto por los rectángulos blancos que ahora se
conservan en las páginas con fondo). Regresiones intactas
(calificaciones 128/128, simposio 603 = 603 y 4 tablas [4,9,16,5],
evolución 66 títulos y 27 numPr, 004 2.603 en el PDF y 2.599 en el
Word con document.xml idéntico a la v0.32 — la diferencia de 4 es
preexistente —, DOCX→PDF 7 páginas, tabla-girada 12 = 12 y 2
tablas, sin-bordes 141 = 141 y 3 tablas, wmode 9 = 9,
habibi-rotated 10 = 10, 027 exacto (80 palabras en el Word;
document.xml idéntico), 017 exacto (356 en el PDF; document.xml
idéntico), 23172 50 = 50, 57639 4 = 4, los 2 /F0 a 12 pt con aviso y
2.903 B, 033 y 007 con document.xml y medios idénticos a la v0.32).
Binario 9.418.608 B (7.702.384 B sin símbolos, +0,6% sobre v0.32);
fuente 32.118 líneas. Coste: el tiempo del corpus sube (suma por
archivo 34,5 s y 16,8 s) por la promoción y la detección de
imposición en las páginas densas (2404 +2,9 s, GeoTopo +3,3 s); el
libro sigue en 0,49 s. Límites que quedan: 69 fallos de corpus (la
mayoría sin contenido recuperable), tablas giradas de 1 fila o
ralas, el derrame del código de barras en LibreOffice, Word real
sin verificar, AES-256 (límite duro), escaneados (Nwish OCR,
aparte). No se toca: pruebas golden/fuzzing (v0.34 — sustituida por
el manejo de excepciones y registro de errores que pidió el
usuario), fidelidad visual (v0.35), AES (v0.36), partir los
archivos grandes (v0.36), modo presentación (v0.37). La licencia no cambia (Cargo.toml sigue
Apache-2.0) y nada se sube a GitHub.

## Alcance de la v0.34 (PDF a Word: excepciones y registro de logs — el PDF corrupto dice su código)

**Problema**: cuando un PDF estaba corrupto o no se podía convertir,
el motor fallaba en silencio o con un error genérico ("Error:
reparación completa imposible", rc=1) que no decía qué estaba roto,
dónde ni qué hacer. El usuario lo pidió directamente: un sistema de
excepciones y registro que informe cuando un PDF está corrupto o no
se convierte bien.

**Módulo nuevo `src/registro_logs.rs`**: niveles INFO / AVISO /
ERROR con marca de tiempo (hora de México, UTC-6), contexto
(archivo, página, función) y mensaje claro en español. El log sale
por stderr durante la conversión y con el flag del CLI `--log
archivo.log` se escribe también a ese archivo. Sin dependencias
nuevas: la hora se calcula de `SystemTime` y el registro global va
detrás de un `Mutex` (`OnceLock`), así las funciones libres del
motor no cambian de firma; para probar hay instancias locales sin
salida.

**Taxonomía de errores (código, título y qué hacer)**: E001 no se
pudo leer el archivo, E002 cabecera rota, E003 xref/tráiler
corruptos, E004 sin páginas, E005 sin contenido legible, E006
cifrado sin contraseña, E007 flujo truncado, E008 imagen con datos
incompletos, E009 límite de recursos (512 MB), E010 no se pudo
escribir el Word, E000 sin clasificar. `ErrorNwish` lleva el código,
el detalle y el contexto, y `clasificar()` reconoce los mensajes ya
existentes del motor y de lopdf ("reparación completa imposible" →
E003, "sin páginas" → E004, "no recuperó contenido legible" → E005,
"Invalid file trailer" → E003...); si el mensaje ya trae un código,
se respeta.

**Cableado**: la carga y los intentos de reparación en
`pdf_entrada.rs` (el fallo de carga, la reparación sin contenido
legible, el cifrado sin contraseña, el fallo de una página con su
número, el reintento que no recupera nada y la imagen con datos
truncados), el guardia de contenido y la escritura del .docx en
`pdf_a_word.rs` (E005, E010), y la lectura/escritura de archivos
(E001/E010). El reporte gana una sección de **Diagnóstico** con el
código, el motivo y la acción (o "Sin errores ni avisos"); va antes
de la lista de avisos a propósito, porque el corredor del corpus
cuenta como avisos todas las líneas con "-" tras "Avisos:".

**CLI**: resumen final claro — "Conversión completada",
"Conversión completada con avisos (N)" o "PDF corrupto: E003 — ...".
Códigos de salida: 0 bien, 1 corrupto/no convertible, 2 con avisos,
3 uso incorrecto (antes el uso incorrecto salía con 2 y las
conversiones con avisos con 0: los scripts deben actualizarse; el
corredor del corpus ya acepta el 2 como "con avisos"). Word a PDF
sigue en 0/1.

**De otra IA (parche 1 sobre la v0.31)**: se incorporó su arreglo
de `atrapar_panico` (ya no toca el hook global de pánico: cambiarlo
en cada llamada es estado compartido y puede interferir con
conversiones concurrentes desde JNI; `catch_unwind` sigue
convirtiendo el pánico en error) y sus 3 pruebas de `desempaquetar`,
adaptadas a nuestra firma actual `(Vec<u8>, bool)` — el `bool` dice
si se rellenó con ceros (nuestra decisión: avisar y seguir, E008,
no tumbar la conversión por un flujo corto). NO se tomó su rechazo
de datos truncados ni sus topes (ya los teníamos en la v0.32). Nota:
sin el hook silenciado, el hook por defecto de Rust imprime una
línea de pánico en stderr antes del error limpio con su código.

**Verificación (fusión sobre la v0.33 terminada)**: el parche aplicó limpio
(30 hunks, 7 archivos; la v0.33 queda intacta: el parche no toca
`reconstruccion.rs` y sus cambios en `pdf_entrada.rs` caen en otras
zonas). `cargo test` **23/23** (19 de la copia + 4 nuevas de
`normalizar_args`); compilación **0 avisos**. Corpus sin cambios de
clase (KillerPDF 91/150/69, py-pdf 17/24/0, iguales a la v0.33); los
9 archivos con `docx_bytes` distintos tienen su `document.xml`
byte a byte igual a la v0.33 (solo marcas de tiempo del ZIP).
Regresiones intactas (calificaciones 128/128, simposio 603 = 603 y
4 tablas [4,9,16,5], evolución 66 títulos y 27 numPr, 004 2.603 =
2.603 con los 4 folios como campo PAGE, DOCX→PDF 7 páginas,
tabla-girada 12 = 12 y 2 tablas, sin-bordes 141 = 141 y 3 tablas,
wmode 9 = 9, habibi-rotated y 027 con `document.xml` idéntico a la
v0.33, 23172 50 = 50, 57639 con `document.xml` idéntico a la v0.33,
los 2 /F0 a 12 pt con aviso, 033 y 007 con `document.xml` y medios
idénticos). Similitudes estrictas `<w:t>`: 98,86% / 95,13% / 98,41%
/ 99,28% en bruto Cosmos (57.358/57.772, +1 coincidencia frente a
la v0.33); evolución 100% en renderizado. LibreOffice: Cosmos 327
pp, evolución 23 pp (igual que la v0.33). Prueba de corruptos con
8 FALLA del corpus más 2 sintéticos, con la salida real del log y
el resumen del CLI; re-verificado en el árbol fusionado: texto
plano con .pdf da E002 con rc 1, el simposio da rc 2 con
"Conversión completada con avisos (2)" y `--log` escribe el archivo
en las dos posiciones. **Bug encontrado en la fusión**: `--log`
antes del subcomando rompía el despacho (`main()` miraba `args[1]`
y trataba el flag como archivo de entrada) — se arregló con
`normalizar_args` (los flags van al final del argv normalizado;
4 pruebas nuevas).

## Alcance de la v0.35 (PDF a Word: fidelidad visual — el Word SE VE como el PDF, y el motor lo comprueba solo)

**Problema**: el contenido del libro estaba completo (99,27%),
pero el Word no SE VEÍA como el PDF: la banda azul del capítulo
salía #0048E0 cuando el original es #1C4F9C y sin llegar a los
bordes; el título "Agradecimientos" salía debajo de la banda y a
la izquierda, cuando en el original va montado sobre el borde
inferior de la banda y a la derecha; el renglón "vicepresidente
del CSIC" salía pegado ("vicepresidentedel"); el pie de la Figura
1.1 se amontonaba con líneas encimadas y sin fondo azul; las
Figuras 23.1/23.2 se apilaban en vertical; el cuerpo del capítulo
salía a todo lo ancho en vez de en columna angosta centrada; y
los folios decían 18 y 150 donde el libro dice 20 y 111. El
usuario lo ordenó directamente (2026-12-03 12:28 y 12:30): para
PDF→Word no importa la velocidad, importa la fidelidad — Rust ya
da la velocidad de sobra, así que el margen se gasta en
fidelidad. Esta v0.35 sustituye al AES en el orden del plan (AES
queda para después).

**Qué cambia**:

1. **Color CMYK calibrado** (`pdf_entrada.rs`,
   `cmyk_a_rgb_f32` / `cmyk_a_rgb_u8`): la fórmula ingenua
   (1−C)(1−K) daba (0,72,224) = #0048E0 para la banda del
   capítulo; Poppler la renderiza (28,79,156) = #1C4F9C y
   Ghostscript (0,83,155). Se generó un PDF sintético de 500
   muestras CMYK, se renderizó con pdftoppm y se ajustó un modelo
   lineal por canal sobre el residuo frente a la fórmula ingenua
   (términos C, M, Y, K, CK, MK, YK, CM, CY, MY, sin
   intercepto para que el blanco siga siendo exactamente
   (255,255,255) y no se rompa la detección de rectángulos
   blancos). Error medio 2,4/4,1/4,7 sobre 255; la banda predice
   (25,72,160) = #1948A0 frente al real (28,79,156). Los 7 sitios
   con la fórmula ingenua pasan por el ayudante central. La banda
   del capítulo ahora es #1948A0 y el título #98A7DA. 3 pruebas
   nuevas (banda a ±10 del real, blanco exacto, negro puro oscuro).
2. **Palabras pegadas** (`reconstruccion.rs`,
   `fusionar_capitulares`): al quitar la letra capitular de su
   renglón se recalculaba el tamaño pero no la `x` — el renglón
   "ste volumen…" conservaba x=210,5 (la "E") en vez de 230,3 y
   el control de continuación (`|x − x0| ≤ 10`) fallaba (19,8 >
   10), partiendo cada renglón en su propio párrafo y perdiendo
   el espacio de unión. Ahora `out[i].x` es el mínimo x de los
   fragmentos que quedan. La página del capítulo es un solo
   párrafo fluido con capitular y "vicepresidente del CSIC" bien
   separado (verificado en el render de LibreOffice).
3. **Banda a sangre + título sobre el borde + columna del
   capítulo** (`reconstruccion.rs` `ajustar_pagina_capitulo` +
   `docx_salida.rs`): una página con banda (rectángulo relleno
   no blanco, x≤2, x+w≥ancho−2, w≥100, h≥40, y≤10, no diapositiva)
   se emite como `Bloque::Forma { anclado: true, detras: true }`
   → `wp:anchor` con behindDoc=1 y y≥0 (la banda y=−5,2 queda en
   0 con altura 201,6, borde inferior exacto). Nuevo
   `Bloque::Espaciador { alto_pt }` (párrafo vacío con interlínea
   exacta) que coloca el título para que sus glifos crucen el
   borde inferior de la banda: alto = titulo_y − 0,9×titulo_tam −
   espacio-antes del estilo (Heading1 12 pt) − margen superior −
   1,0 (párrafo portador), entre 0 y 400; el título y el cuerpo
   ganan `sangria_izquierda_pt` medida del PDF (columna del 55%)
   y el título pierde su `espacio_antes_pt` (evita doble conteo:
   el espacio-antes SÍ se respeta a mitad de página, a diferencia
   de tras un salto). La página del capítulo se cierra con
   `Bloque::CambioColumnas { num: 1, minimo: true }` al final de
   sus bloques — sin él, la sección de 2 columnas que gobierna la
   página (el sectPr siguiente manda sobre la sección que termina
   en él, comprobado con dos .docx mínimos) estrechaba el título
   a 4 renglones ("Agr / adec / imie / ntos") y el cuerpo caía a
   la columna izquierda. El cierre va pegado al sectPr del último
   párrafo de la página (no como párrafo aparte) y el salto de
   página siguiente se difiere como pageBreakBefore (la lista de
   `siguiente_es_parrafo` ya incluye CambioColumnas y
   CambioSeccion) para no duplicar el salto. Verificado en el
   render: título en una línea sobre el borde, cuerpo en columna
   angosta, capitular "E" visible, folio "13" abajo a la derecha.
   **Límite honesto**: en LibreOffice la columna del cuerpo queda
   ~130 pt a la izquierda de la del PDF (el ancho es el correcto,
   351 pt; la interacción framePr dropCap + sangría no aplica la
   sangría completa en LO) y el cierre añade 1 página en blanco
   en LO tras el capítulo 14 (p96: el salto de sección + el salto
   de página duplican el salto en LO; en Word un salto de sección
   continuo no pagina, así que ahí no debería salir en blanco —
   sin verificar desde aquí, queda para la prueba en el teléfono).
   Coste total: LibreOffice 317 pp (era 327).
4. **Pie de la Figura 1.1** (dos errores reales, no uno): el
   párrafo "Nos olvidaremos…" es texto del cuerpo (x=221,5),
   no continuación del pie — su falta de azul es correcta. Los
   errores eran (i) interlínea: el pie tenía `w:line="180"`
   exacto (9 pt, factor 1,25×7 pt) cuando el paso del PDF es
   10,3 pt; nuevo campo `paso_linea_pt` en `Bloque::Parrafo`
   (mediana de los saltos de línea base, entre tam_max y
   2,5×tam_max) que el escritor usa como `w:line` exacto (el pie
   queda en 206 = 10,3 pt); (ii) marcas de super/subíndice
   falsas en 3 corridas del pie (desplazamiento −0,00 en el PDF):
   la fusión de líneas de fragmentos desplazados (v0.11) unía
   líneas del pie con líneas del cuerpo (a 3,1–4,6 pt en y, ratio
   de ancho ≤0,6, sin solape en x — cierto entre columnas); el
   guarda `sin_solape` se cambió por `cerca_horizontal` (el hueco
   entre rangos x debe ser ≤12 pt; el hueco pie/cuerpo era 35,7
   pt). El pie queda con 0 vertAlign y paso 10,3 pt, legible sin
   solapes.
5. **Figuras 23.1/23.2** (`recoger_figuras_en_columna`): ahora
   empareja por geometría (por y), no por orden de bloques — solo
   recogía un par (imagen, pie) por rectángulo y luego borraba el
   rectángulo, así que la segunda figura perdía su azul. Cada
   imagen dentro del rango y del rectángulo se empareja con el
   primer párrafo del mismo sombreado cuya y cae justo debajo de
   la imagen (−12..+60 pt). **Regla de figura ancha**: una figura
   más ancha que la columna (la foto 23.2, 339 pt contra columna
   de 205 pt) NO se encoge a la columna (la distorsionaba) — solo
   su pie se recoge en la columna; la foto queda a su tamaño
   medido. Verificado: "Figuras recogidas en su columna lateral:
   2", los dos pies con 1948A0, legibles sin solape.
6. **Bandas laterales rescatadas** (`pdf_entrada.rs`,
   `dibujo_consumido`): en las pp. 74/85 del PDF la banda
   superior azul (612×181) se perdía — `dibujo_consumido` la
   comía como "fondo de celda". Exención: un rectángulo no blanco
   con geometría de banda (x≤2, x+w≥ancho−2, y≤10, h≥40) o de
   columna lateral (w≤60% de la página, h≥150), sin texto
   encima y sin imagen que lo cubra del todo, nunca se consume.
   Verificado: pp. 74/85 con dibujos 2→3 (la banda sobrevive) y
   p209 sin rescatar (su columna está detrás de la foto).
   **Límite honesto**: en el render el texto fluido de esas
   páginas no baja por debajo de la banda rescatada y las 2
   primeras líneas se le superponen en LO — falta empujar el
   contenido bajo las bandas superiores (v0.36).
7. **Firmas de la p13** (orden aparte del usuario): la similitud
   de la página era 88,9% y se sospechaba pérdida de "ANTXÓN
   ALBERDI / SILBIA LÓPEZ DE LACALLE". **No estaban perdidas**:
   el motor las extrae (fines de renglón x=558,6, y=176,0/188,8)
   y están en el Word como versales (verificación 54 PDF contra
   53 Word — la diferencia es el folio, campo PAGE). El 88,9%
   era un artefacto del script de comparación (cuenta por
   `<w:t>`, y "A"+"NTXÓN" nunca casa con "ANTXÓN"; el propio
   `verificacion.rs` une las corridas por párrafo y las cuenta
   bien; unirlas también en el script bajaba el global a 98,40%
   porque pdftotext también fragmenta las versales, así que se
   revirtió y se dejó el método de siempre). **Hueco real
   encontrado: la alineación** — en el PDF van a la derecha y en
   el Word salían a la izquierda. Arreglo en `sangria_derecha`
   (v0.35): una línea sola que termina a ≤6 pt del borde derecho
   del área de texto, mide <50% del ancho y empieza ≥60 pt a la
   derecha del borde izquierdo gana `jc=right` con su sangría
   medida. 3 pruebas nuevas. Verificado en el render: las firmas
   a la derecha como en el original.
8. **Paridad de paginación (medida, no un cambio de código)**:
   el motor YA emite un `SaltoPagina` tras cada página del PDF
   desde la v0.8 (200 pageBreakBefore en 230 páginas; el resto lo
   cubren los cambios de sección, la portada y la última página).
   El desvío de LO (317 contra 230) es desbordamiento
   (sustitución de fuente Frutiger→Noto Sans + imágenes/tablas
   que se derraman), no saltos que falten. Los folios siguen
   desfasados (LO p19 dice 19 donde el libro dice 20; LO p146
   dice 146 donde el libro dice 111) — la paridad completa queda
   para la v0.36 (figuras ancladas/flotantes y secciones de 1 pt).
9. **Verificación visual automática** (nuevo
   `src/verificacion_visual.rs`, la orden del usuario de las
   12:30 — queda como chequeo permanente tras cada versión):
   compara el .docx escrito contra el PDF original, página por
   página: 50% palabras (mín/máx), 30% colores dominantes
   (colores del PDF presentes en el segmento), 20% imágenes
   (mín/máx); página vacía contra vacía = 100. **Segmentación**
   de document.xml en los saltos del propio escritor
   (pageBreakBefore abre la siguiente, `<w:br w:type="page"/>`
   cierra la actual, sectPr no continuo cierra la página y
   continuo no) y **alineación** contra las páginas expandidas
   (pliegos e imposiciones, nuevo ayudante público
   `paginas_expandidas`; las mitades de la portada partida se
   fusionan por número) — sin esa alineación la media salía un
   falso 69,2%. **Imágenes**: solo `pic:pic` (los `wp:extent`
   de las formas nativas inflaban el conteo) con su área, y se
   excluyen los fondos (≥80% de la página) en ambos lados
   (las imágenes de encabezado viven en header*.xml y las cubre
   el conteo global de medios). **Colores dominantes**: rellenos
   y dibujos con área ≥5% de la página, sin blanco, sin los
   rectángulos cubiertos del todo por una imagen. **Bug
   encontrado y arreglado en el camino**: los `<w:p/>` vacíos
   llegan como `Event::Empty` sin End y atascaban la guarda de
   profundidad del párrafo (la segmentación colapsaba a 48
   segmentos y la media a 26,0%). El reporte gana la sección
   **"Verificación visual"** (media + peores páginas <85, sin
   "-" al inicio de línea para no confundir al corredor del
   corpus). 8 pruebas nuevas. **Resultados**: Cosmos **99,5%**
   (230 páginas, 0 por debajo de 85), simposio **100,0%**,
   evolución **96,0%** (1 página por debajo: la diapositiva 1,
   artefacto conocido del contador de pies en diapositivas de
   540 pt), calificaciones **100,0%**. **Límite honesto del
   bucle**: puntúa palabras, colores e imágenes, pero NO detecta
   solapes de texto sobre una banda ni desplazamientos de
   columna — eso lo sigue viendo el ojo humano en el render.

**Verificación**: `cargo test` **40/40** (36 lib + 4 docx_salida;
23 en la v0.34); compilación **0 avisos**. Corpus sin cambios de
clase con el binario final (KillerPDF **91/150/69**, py-pdf
**17/24/0**, iguales a la v0.34; los resultados-v034 no se
tocaron, md5 verificados antes y después; los 22+6 archivos con
`docx_bytes` distintos tienen 0 diferencias en `palabras` entre
v034 y v035 — las diferencias son formato/color/unión de
guiones, verificadas por muestreo en document.xml: UMURF −4
palabras son guiones que se unen, no pérdidas; GeoTopo −4 son
fragmentos de guion; 004/027/017 con document.xml idéntico a la
v0.34). Regresiones intactas (calificaciones 128/128,
simposio 603 = 603 y 4 tablas [4,9,16,5], evolución 66 títulos y
27 numPr, 004 2.603 en el PDF y 2.599 en el Word — artefacto de
conteo preexistente, document.xml idéntico —, DOCX→PDF 7
páginas, tabla-girada 12 = 12 y 2 tablas, sin-bordes 141 = 141 y
3 tablas, wmode 9 = 9, habibi-rotated 10 = 10, 027 exacto (80
palabras), 017 exacto (379 palabras), 23172 50 = 50, 57639
4 = 4). Similitudes estrictas `<w:t>`: 98,86% / 95,13% /
98,41% / **99,27% en bruto Cosmos** (57.344/57.763; ≈99,7%
ajustando folios; las −13 frente a la v0.33 son las palabras del
lomo duplicadas que la v0.33 quita a propósito); evolución 100%
en renderizado. LibreOffice: Cosmos **317 pp** (era 327), evolución
23 pp (igual). Render visual del libro completo verificado a mano
(portada partida, capítulo p13, Figura 1.1 p19, Figuras 23.1/23.2
p146, bandas pp. 74/85). Binario 9.543.544 B (7.805.040 B sin
símbolos); fuente 34.561 líneas. Coste: el tiempo del corpus
sube (KillerPDF 48,5 s, py-pdf 13,6 s) por el pase de
organización y la verificación visual — aceptado por el usuario
(la fidelidad manda sobre la velocidad). Límites que quedan:
folios desfasados (paridad de paginación), texto sobre las bandas
rescatadas, columna del capítulo desplazada ~130 pt en LO
(framePr + sangría), 1 página en blanco en LO tras el capítulo
14, figuras apiladas en flujo (no ancladas), el patrón
`CambioColumnas` {2}…región…{1} está invertido frente a su
intención (las regiones salen a 1 columna y los huecos a 2 —
comprobado con .docx mínimos; hay que colocar el sectPr DESPUÉS
del contenido que gobierna, v0.36), 69 fallos de corpus, AES-256
(límite duro), escaneados (Nwish OCR, aparte). No se toca: AES
(v0.36), partir los archivos grandes (v0.36), modo presentación
(v0.37). La licencia no cambia (Cargo.toml sigue Apache-2.0) y
nada se sube a GitHub.

## Alcance de la v0.36 (PDF a Word: estructura + cerrar lo visual de la v0.35 — la v0.36 del análisis de Gemini)

**Problema**: la v0.35 dejó el Word viéndose como el PDF en lo
esencial, pero con tres huecos medidos en el render de
LibreOffice: el patrón `CambioColumnas` {2}…región…{1} estaba
invertido (las regiones salían a 1 columna y los huecos a 2, porque
el sectPr en Word gobierna la sección que termina en él, no la que
empieza); el texto se superponía a las bandas superiores
rescatadas (pp. 74/85); y el libro salía a 317 páginas en LO
contra 230 del PDF. Y por dentro, el motor tenía su mayor
fragilidad: `pdf_entrada.rs` (~11.900 líneas) y
`reconstruccion.rs` (~10.500 líneas) hacían demasiado, con solo 40
pruebas para ~34.500 líneas. El usuario lo ordenó (2026-12-03
14:55, "Continuemos, que nos falta"): primero cerrar lo visual,
después el refactor de estructura con cambio de comportamiento
cero. Esta v0.36 es la v0.36 del análisis de Gemini (estructura);
AES y el modo presentación quedan para después.

**Qué cambia (Parte A — visual)**:

1. **CambioColumnas ya no invertido** (`docx_salida.rs`,
   `sect_columnas` + `cerrar_con_sectpr`): cada
   `CambioColumnas` cierra la región anterior con el sectPr de
   las columnas que le corresponden (el sectPr va DESPUÉS del
   contenido que gobierna); el cierre de capítulo (`minimo`)
   conserva su comportamiento. Y en `ajustar_pagina_capitulo`
   (paso 6b nuevo): en una página de capítulo, los abridores {2}
   de regiones de TEXTO pasan a {1} (los de figuras se dejan),
   así el cuerpo del capítulo queda a 1 columna y las figuras
   conservan su 2. Verificado con .docx mínimos: el sectPr en un
   párrafo normal funciona; la sangría en el párrafo del sectPr
   solo estrecha ese párrafo. Las regiones de 2 columnas del libro
   ahora renderizan a 2 columnas en LO y los huecos a 1.
2. **Figuras con su pie, juntas** (`recoger_figuras_en_columna`):
   cada par figura+pie se envuelve en su propia sección {2}…{1},
   así el pie no se separa de su foto. La Figura 1.1 sale con la
   foto a la izquierda y el pie a la derecha sobre azul, completo
   y legible (medido con bbox: 11 líneas, x=316..469, sin solape
   ni recorte); la Figura 23 sale con sus dos pies sobre azul y
   legibles.
3. **Bandas pp. 74/85**: el texto ya no se superpone a las
   bandas rescatadas en LO (pp. 134 y 154 del render); el
   contenido baja por debajo de la banda. El lado a lado
   (texto-izquierda + foto-derecha) se pierde en LO — es el mismo
   hueco de layout consciente de imágenes que la Fig. 23, para la
   v0.37.
4. **Título de capítulo**: medido con bbox, los glifos de
   "Agradecimientos" cruzan el borde inferior de la banda
   (y=199, borde ~206), como en el original.
5. **Columna del capítulo**: límite de LibreOffice, probado con
   .docx mínimos — la sangría `w:ind left=3545` SÍ está en el XML
   (205 párrafos) y LO la respeta en párrafos normales, pero la
   IGNORA en párrafos con capitular (la "E" grande y el texto
   salen en x=53 en vez de x=230). En Word debería respetarse; la
   prueba del teléfono es decisiva. No se tocó el espaciador para
   LO.
6. **Páginas en blanco**: no se arreglan en esta versión — en LO
   suben (96 páginas solo con folio, casi todas de figuras que se
   derraman a página propia por las imágenes grandes en secciones
   de 2 columnas). En Word un salto de sección continuo no
   pagina, así que ahí no deben salir; no se rompió el
   comportamiento de Word por arreglar LO.
7. **Folios**: sin cambio — los pies muestran el número de página
   de LO, no el folio del libro (LO 19 contra 20, LO 146 contra
   111 en v0.35; en v0.36 la Fig. 23 cae en LO p192). El desfase
   es paginación, no numeración.

**Qué cambia (Parte B — estructura, cambio de comportamiento
cero)**:

1. **`src/pdf_reparacion.rs` (nuevo, 1.130 líneas)**:
   el grupo de reparación de `pdf_entrada.rs` (reparar xref y
   trailer, longitudes de stream, páginas huérfanas) más los
   ayudantes de diccionario que necesita (`dict_get`, `resolver`,
   `nombre_a_str`).
2. **`src/lineas.rs` (nuevo, 1.001 líneas)**: `Linea` y toda
   la maquinaria de líneas (`agrupar_lineas`, `texto_linea`,
   `marcar_subrayados`, `marcar_resaltados`, `hueco_entre`,
   `racimos`, `segmentos_de_linea`) más `Corrida` y `VertAlign`
   (que son conceptos de línea; `docx_salida.rs` y
   `verificacion.rs` actualizan su import).
3. **`src/documento_logico.rs` (nuevo, 693 líneas)**: el
   documento lógico intermedio — `Bloque`, `DocumentoSalida`,
   `ParrafoTexto`, `Celda`, `Lista`, `Estilo`,
   `ReporteReconstruccion` y los tipos de fila —, el cimiento del
   híbrido de la v0.37 (texto fluido + cuadros posicionados: los
   cuadros serán una variante más de `Bloque`, sin tocar el resto
   del motor).
4. **`src/config.rs` (nuevo)**: `Config` reúne los umbrales
   desperdigados con sus valores por defecto exactos
   (`hueco_segmento_min_pt` 10,0, `solape_figura` 0,5,
   `paso_linea_max_factor` 2,5, `espacio_factor` 0,1,
   `tolerancia_base_pt` 0,4, `tolerancia_linea_pt` 0,5). Cableado
   en v0.36: `reconstruir` recibe `&Config` y lo pasa a
   `reconstruir_pagina`, `reconstruir_rotados`,
   `detectar_cuadros_texto`, `construir_cuadro`,
   `lineas_a_parrafos` y `parrafo_de_lineas`; `paso_linea_max_factor`
   se usa en `parrafo_de_lineas`. El resto de campos están
   reunidos con su valor actual y su cableado (que exige pasar
   `&Config` por `agrupar_lineas`, `texto_linea`,
   `Linea::corridas` y `region_a_tabla`) es el siguiente paso.
5. **Pruebas 40 → 62**: 9 nuevas en `lineas.rs`, 6 en
   `pdf_reparacion.rs`, 5 en `documento_logico.rs`, 2 en
   `config.rs`. Cada módulo nuevo partido tiene al menos una
   prueba.

**Verificación (de primera mano)**: `cargo build --release` 0
avisos; `cargo test --release` 62/62. El `document.xml` de los 4
documentos es **byte-idéntico** al de la v0.35 tras el refactor
(Cosmos 12.992 `<w:t>`, evolución 111, simposio 755,
calificaciones 851). Corpus: KillerPDF **91/150/69**, py-pdf
**17/24/0**, **0 cambios de clase**; md5 de
`resultados-v035.jsonl` intactos. Similitud Cosmos **99,29%**
(57.319/57.730), idéntica a la v0.35; verificación visual del
motor **99,5%** (230 pp, 0 por debajo de 85). Regresiones intactas
(calificaciones 128/128, simposio 4 tablas, evolución 66 títulos
y 27 numPr, DOCX→PDF 7 páginas). LibreOffice: Cosmos **412 pp**
(era 317) — el aumento es paginación de LO por el 2-col correcto
(probado con un control: 360 párrafos en 1 sección = 23 pp, en 60
secciones alternas 1/2 col = 24 pp; el 2-col correcto es ~18% más
alto en LO que el 1-col y las figuras grandes se derraman), no
pérdida de contenido; en Word el conteo puede diferir y la prueba
del teléfono es decisiva. Binario 9.575.824 B; fuente 35.107
líneas. **Límites honestos**: la Fig. 23 no es texto a 2 columnas
en el PDF — es texto angosto a la izquierda + figuras a la derecha
(vía tabla); el pie 23.1 sale completo pero partido en dos zonas
de la página (inicio bajo la foto, continuación arriba a la
derecha); la columna del capítulo no se respeta en LO en párrafos
con capitular; las páginas en blanco de LO suben; los folios
siguen desfasados. No se toca en esta versión: AES-256 (límite
duro), modo presentación, layout consciente de imágenes (v0.37),
las reglas horizontales bajo encabezados (Planetas: el arreglo
`w:pBdr` está diseñado y medido, queda para la v0.37 con su
guarda y su corpus), Nwish OCR (aparte). La licencia no cambia
(Cargo.toml sigue Apache-2.0) y nada se sube a GitHub.

## Alcance de la v0.32 (PDF a Word: seguridad y fuentes — la v0.32 del análisis de Gemini, más el pliego pendiente de la v0.31)

**Problema**: el análisis de Gemini sobre la v0.31 encontró el
bug visible más grande del motor: el .docx declaraba
"TimesNewRomanPS" 98 veces y nunca "Times New Roman", y Word no
conoce ese nombre PostScript — sustituía todo el texto serif por
una sans en negrita. Además confirmó 45 espacios dobles en
evolución y tres riesgos de seguridad reales (zlib sin tope,
tamaños de imagen sin validar, un `partial_cmp().unwrap()` que
entra en pánico con NaN), y que el dlopen de libbrotlidec.so.1
casi seguro siempre falla en Android.

**Qué cambia**:

1. **Mapeo de nombres de fuente** (`pdf_entrada.rs`,
   `familia_sin_mapear` + `gemela_metrica`): se quita el prefijo
   de subconjunto (`ABCDEF+`) y los sufijos `MT`/`PS`, se conserva
   el peso (`-Light` → ` Light`, `-Medium` → ` Medium`) y se
   mapea `TimesNewRomanPSMT` → `Times New Roman` (la negrita queda
   como atributo, porque ya se deriva de `contains("Bold")`),
   `Calibri-Light` → `Calibri Light`, `ArialMT` → `Arial`. La
   evolución declara "Times New Roman" 98× y 0 "TimesNewRomanPS";
   su portada se ve serif en el render (antes sans en negrita).
2. **Espacios** (`reconstruccion.rs`, `Linea::corridas`): un hueco
   ancho es un solo espacio (antes el ratio daba 2 o más), y el
   texto de cada segmento se colapsa (2+ espacios → 1) quitando el
   espacio inicial cuando el texto anterior ya termina en espacio
   o se añade el espacio de unión ("EL " + " PROCESO" ya no sale
   con dos). La sangría inicial de la línea se conserva (puede ser
   intencional). Evolución: 0 ocurrencias de 2+ espacios en `<w:t>`
   (eran 45). El Cosmos gana 14 coincidencias (57.357 → 57.371).
3. **Topes de seguridad** (`pdf_entrada.rs`): nueva constante
   `MAX_DESCOMPRIMIDO` (512 MB). `descomprimir_zlib` usa
   `take(MAX+1)` (antes `read_to_end` sin tope);
   `deshacer_predictores` calcula `bytes_fila` y el total con
   aritmética `u64` y `checked_mul` con el mismo tope;
   `desempaquetar` devuelve `(Vec<u8>, rellenado)` y
   `muestras_a_rgb` devuelve `(Vec<u8>, rellenado)`, y
   `decodificar_imagen_datos` pliega el aviso en el reporte
   ("Imagen …: faltaban datos y se rellenó con ceros (puede verse
   negra)"): antes la imagen salía negra sin aviso. El único
   `partial_cmp().unwrap()` del código
   (`pdf_entrada.rs`, orden de segmentos) pasa a
   `unwrap_or(Equal)`; los demás ya usaban `unwrap_or`. La
   compilación queda con 0 warnings (se corrigieron también 4
   `let mut` innecesarios preexistentes).
4. **Brotli** (`Cargo.toml`, `pdf_entrada.rs`): el dlopen de
   `libbrotlidec.so.1` se reemplaza por el crate
   `brotli-decompressor 4` (Rust puro, mismo tope de 512 MB). El
   033-brotli-predictors sale byte a byte igual (13.117 B, 2
   medios) y el 007 también (5.989 B, 6 medios).
5. **Pliego** (`reconstruccion.rs`, `expandir_pliegos` +
   `partir_pliego` + `es_pliego`): una página mucho más ancha que
   alta Y que la mediana del documento (la mediana se calcula
   sobre las demás páginas, para que un documento de una sola
   página no se parta por error) se parte en dos verticales
   (contraportada y portada): fragmentos e imágenes por el centro
   de su caja, reglas/rellenos recortados por el lomo, contadores
   en la primera mitad para no duplicar totales, marcador interno
   emitido una sola vez por número de página. El reporte cuenta
   los pliegos partidos (`ReporteReconstruccion.pliegos_partidos`).
   Verificado en sintético (página 1224×792 + normal 612×792: 1
   pliego partido, 3 = 3 palabras, 2 `pageBreakBefore`, línea en
   el reporte; diapositivas 960×540 no se parten). **La portada
   del Cosmos NO se parte en esta versión**: medida de primera
   mano, su MediaBox es 612×792 — no es una página ancha —, el
   texto de la portada vive fuera de la hoja (título en x = 660,
   hasta 837 pt) y la imagen+panel (Flammarion, x ≈ 302..533 pt)
   caen a la izquierda del lomo, así que partir por x = 612
   dejaría la portada sin imagen; su CropBox (297..572 × 125..398)
   y la página 2 (portada interior, solo el título) confirman que
   es un artefacto de imposición, no un pliego limpio. Queda medido
   y documentado para la v0.33. La portada del Cosmos en LibreOffice
   sale idéntica a la v0.31 (diferencia media de píxel 2,25/255,
   solo antialiasing de la fuente).

**Verificación**: corpus KillerPDF 91/150/69, py-pdf 17/24/0 —
0 cambios de clase, 0 contadores distintos, 0 avisos distintos
(28 + 15 archivos solo con bytes distintos, a la baja, por los
espacios y los nombres de fuente); 0 pánicos, 0 colgados, 0 .docx
inválidos. Similitudes estrictas `<w:t>` vs pdftotext: simposio
98,86% (605/612), evolución 95,13% (664/698), calificaciones
98,41% (248/252), Cosmos 99,31% en bruto (57.371/57.772) y ≈99,7%
sin contar los folios (campos PAGE). Texto renderizado vs
renderizado (pdftotext del PDF renderizado en LO del .docx):
evolución 100% (698/698), Cosmos 98,36%. LibreOffice: evolución
23 pp (era 25), Cosmos 318 pp (igual). Regresiones intactas
(calificaciones 128/128, simposio 603 = 603 y 4 tablas [4,9,16,5],
evolución 66 títulos y 27 numPr, 004 2.603 = 2.603 sin los 4
folios, DOCX→PDF 7 páginas, tabla-girada 12 = 12 y 2 tablas,
sin-bordes 141 = 141 y 3 tablas, wmode 9 = 9, habibi-rotated
10 = 10, 027 exacto (80 palabras), 017 exacto (356 en el PDF),
23172 50 = 50, 57639 4 = 4, los 2 /F0 a 12 pt con aviso y
2.903 B). Binario 9.364.440 B (7.659.888 B sin símbolos, +2,7%
sobre v0.31 por brotli-decompressor); fuente 31.350 líneas.
Límites que quedan: 69 fallos de corpus (la mayoría sin contenido
recuperable), tablas giradas de 1 fila o ralas, la portada del
Cosmos, Word real sin verificar, AES-256 (límite duro), escaneados
(Nwish OCR, aparte). No se toca: orden de lectura diapositivas
11/19 (v0.33), pruebas golden/fuzzing (v0.34), fidelidad visual
(v0.35), AES (v0.36), partir los archivos grandes (v0.36), modo
presentación (v0.37). La
licencia no cambia (Cargo.toml sigue Apache-2.0) y nada se sube a
GitHub.

## Alcance de la v0.31 (PDF a Word: el pase de organización visual — secciones a 2 columnas, folios pares/impares, capitulares y figuras en su columna)

**Problema**: el contenido del libro estaba completo (99,67%),
pero la organización visual no se parecía al original: el libro
de 230 páginas en PDF salía en 430 páginas en LibreOffice, el
texto a dos columnas salía a una sola columna a todo lo ancho,
la columna lateral azul con figura+leyenda salía como un bloque
azul vacío gigante con la figura debajo y la leyenda como tira
fina a todo lo ancho, la capitular "E" de "Agradecimientos"
quedaba medio fuera del margen izquierdo (la primera línea se
leía "ste volumen...") y el folio "13" quedaba abajo a la
izquierda en vez de abajo a la derecha. Esta es la segunda fase
del pipeline (contenido primero, organización al final): la
v0.31 ordena lo ya convertido para que el Word se parezca al
original, sin tocar el contenido.

**Secciones reales a 2 columnas (`reconstruccion.rs`,
`docx_salida.rs`)**: el brazo `DestinoRegion::Columnas` ya
detectaba el texto a 2 columnas pero lo emitía como párrafos
seguidos a una columna. Ahora emite un nuevo
`Bloque::CambioColumnas { num, espacio_pt, ancho_pt, alto_pt }`
que abre la sección (num=2) antes de los párrafos de las
columnas y la cierra (num=1) después, solo cuando son
exactamente 2 columnas; el hueco entre columnas se mide del
PDF (hueco entre los dos racimos de columna, con tope 12–36 pt;
18 pt en el libro, 19 pt medidos). El escritor emite un sectPr
continuo (`type="continuous"`, con `w:cols w:num="2"
w:space="…"` o num="1", pgSz del bloque, pgMar del documento
y las referencias de encabezado/pie de la sección actual, sin
pgNumType y sin incrementar el contador de sección), con el
salto de página pendiente consumido por `pageBreakBefore`.
El libro trae **107 secciones a 2 columnas** y baja de 430 a
318 páginas en LibreOffice; los 229 saltos de página explícitos
del PDF se quedan (fieles) y las regresiones no se mueven.

**Márgenes por mediana (`reconstruccion.rs`)**: `medir_margenes`
tomaba el mínimo global de x de todas las páginas, y la
portada a sangre y las bandas de capítulo ponían los márgenes
izquierdo/derecho a 0, así que el cuerpo salía a todo lo ancho.
Ahora se mide por página (min_x, max_x) y se toma la mediana
para documentos de mayoría vertical (53/51 pt en el libro:
mediana min_x 53,1 pt, max_x 558,9 pt); en mayoría apaisada
(diapositivas) se mantiene el mínimo global, porque su
contenido es posicional. Las reglas horizontales a sangre no
cuentan (solo si cubren <80% del ancho) y los folios tampoco
(excluidos por `es_folio_pagina`).

**Folios pares/impares (`reconstruccion.rs`,
`docx_salida.rs`)**: nuevo `es_folio_pagina` — un número suelto
de 1–3 dígitos (o "Página N") solo en su línea base (±2,5 pt),
el texto más bajo de la página y separado ≥15 pt del cuerpo —
que se usa en tres sitios: `medir_margenes` (el folio no
ensancha el área de texto), el cálculo de `solo_numero` (el
folio se descarta del cuerpo) y la recogida de `pie_numeros`,
que ahora guarda la página PDF de cada folio y resuelve la
mayoría global y la alternancia por paridad (mayoría ≥70% por
paridad, ≥3 páginas cada una, alineaciones distintas → pie
par/impar). El escritor emite pie par/impar con campo PAGE:
`xml_footer_con` (con el número inicial de página), `xml_footer_
par`, `xml_settings` (`<w:evenAndOddHeaders/>`) y los archivos
`word/footer2.xml` + `word/settings.xml` con sus entradas en
content-types y en las relaciones. El "13" de Agradecimientos
va abajo a la derecha y el "20" abajo a la izquierda, como en
el original. Los 217 folios del libro dejan de ser párrafos
del cuerpo (la verificación baja de 57.398 a 57.131 palabras
en el Word sin perder contenido; la similitud sin folios sigue
en 99,67%, como en el simposio, donde los folios ya eran
campos PAGE). De paso: el detector exige otro texto en la
página — un número solo en una página sin más texto no es
folio, es contenido (el "123" del código de barras de
`cmp_barcodeCodabarTest.pdf` se lo tragaba como folio y salía
0 = 0; ahora 1 = 1) — y el umbral de banda de columnas sube
de 0,4 a 0,5 (la Figura 20.3 compartía 0,42 de líneas base por
casualidad y su tabla 2×4 se perdía como párrafos; con 0,5 el
libro vuelve a 34 tablas, 94 filas).

**Capitulares (`reconstruccion.rs`, `docx_salida.rs`)**: la
letra capitular quedaba en su propio párrafo después de la
primera línea porque su base está abajo de su vano y se
agrupaba con una línea posterior. Nuevo pre-pase
`fusionar_capitulares`: el tamaño del cuerpo es la mediana
de las líneas <13 pt; una línea cuya primera corrida es una
sola letra ≥1,8× el cuerpo, sin marcador de lista y con una
línea del mismo párrafo encima (mismo tamaño ±2, misma x
±10, paso ≤1,6× el cuerpo) mueve la letra a la primera línea
del párrafo (posición 0, reordenada por x) y marca esa línea
con `capitular = Some(profundidad)` (2–5 por tamaño: la J de
30 pt sobre cuerpo de 10,5 pt → 2 líneas). El hueco entre la
letra y la palabra se cierra extendiendo el ancho de la letra
hasta la siguiente corrida: siempre para consonantes (una
consonante nunca es palabra sola en español ni en inglés) y
solo si el hueco es <0,28× el cuerpo para vocales (una vocal
sí puede ser palabra: "A los..."). `Bloque::Parrafo` gana
`capitular`, `sangria_izquierda_pt` y `keep_next`; el escritor
emite `<w:framePr w:dropCap="drop" w:lines="N"/>` y el
interlineado se calcula sin la primera corrida cuando hay
capitular (para que el paso no se infle al tamaño de la
letra). Y al quitar la letra se recalcula el tamaño de su
línea: con el tamaño viejo (30 pt) la continuación salía
Heading1 y en LibreOffice ese Heading1 siguiente hacía que
el párrafo de la capitular se renderizara grande y en
negrita (medido en un docx mínimo: con el Heading1 después,
13,4 pt → 17,9 pt; sin él, normal). Verificado: 50
capitulares en el libro; "Este volumen no hubiera nacido...",
"Juan Sebastián Elcano completó la...", "Cómo y cuándo...",
"Además de su evidente importancia" se leen completos (0
ocurrencias de "E ste volumen", "J uan Sebastián", "A demás",
"C ómo"); en LibreOffice la "E" se ve como letra normal
(LO ignora `framePr dropCap`), en Word debe verse como
capitular.

**Figuras en su columna (`reconstruccion.rs`,
`docx_salida.rs`)**: el rectángulo azul lateral era un
`Bloque::Forma` nativo y la figura y la leyenda, párrafos
sueltos, así que en LibreOffice el azul salía como bloque
vacío gigante. Nuevo post-pase `recoger_figuras_en_columna`
(por página, antes del espaciado de imágenes): un rectángulo
con relleno sólido, ancho ≤60% de la página y alto ≥150 pt,
seguido (≤5 bloques) de una imagen y (≤3 bloques) de un
párrafo con el mismo sombreado que el rectángulo, se recoge:
se suprime la forma y la imagen y la leyenda llevan el fondo
azul y las sangrías medidas sobre la columna que ocupan
(la imagen se encoge si es más ancha que la columna) y
`keep_next` para que figura y leyenda no se partan entre
páginas. Las sangrías se miden sobre la columna (no sobre el
ancho total: con el ancho total la leyenda salía con
`sangria_derecha_pt` 355 pt y, al caer bajo una sección de 2
columnas, LibreOffice la renderizaba una letra por línea) y,
si en la página no hay cambio de columnas, se asume 2
columnas (el caso estrecho y seguro: en 1 columna la leyenda
sale ancha pero visible, nunca invisible). El reporte cuenta
"Figuras recogidas en su columna lateral: 17" en el libro.
Verificado: la Figura 1.1 deja de ser un bloque azul vacío
y su leyenda se lee en la LO p. 17; la Figura 23.1 sale
completa con su leyenda azul en la LO p. 148 (antes cortada
por la derecha); la Figura 23.2, foto grande con su leyenda.

**Portada pliego (medida, no implementada — v0.32)**: la
página 1 del libro es un pliego (contraportada + lomo +
portada lado a lado) que el docx aprieta en una página
vertical: el texto de la contraportada se corta por la
derecha, el título se duplica y el lomo se pierde. Medido:
no hay `titlePg` ni sección de portada (la imagen/pliego no
cumple la regla del ≥80% de una sola imagen); los primeros
bloques son la fila panel+foto, el slug de InDesign ("04 Un
viaje al Cosmos okok 18/5/07 13:12 Página 1"), "4",
"COLECCIÓN DIVULGACIÓN" dos veces (contenido real del PDF),
"Un viaje al Cosmos / en 52 semanas" dos veces y la
contraportada con sombreado C6CFCF y línea 150 (7,5 pt exacto;
corridas a 6 pt, probablemente el texto del pliego escalado).
El corte horizontal en LO es sustitución de fuente + ancho
del pliego, no un fallo de envoltura. Partir el pliego en
dos páginas verticales (o una sección apaisada) arriesga las
regresiones y queda para la v0.32, con estas medidas.

**Verificación visual (render LO, 4 páginas muestreadas)**:
portada (LO p. 1) sin cambios — el pliego sigue apretado,
para la v0.32; "Agradecimientos" (LO p. 12): banda azul ✓,
"Este volumen no hubiera nacido..." completo en tamaño
normal (13,6–14,3 pt medidos), cuerpo en columna estrecha
(~30 caracteres por línea), folio "12" abajo a la derecha ✓
(queda: el título bajo la banda en vez de solapando su borde
inferior a la derecha, y la columna a la izquierda en vez de
centrada como en el original); Figura 1.1 (LO p. 17): bloque
azul vacío fuera, figura visible arriba a la izquierda con
su leyenda azul debajo, cuerpo a dos columnas, título
"Midiendo el infinito" ✓ (queda: la leyenda desborda 1–2
líneas el azul por abajo); dos columnas / Figura 23.1 (LO
p. 148): cuerpo a dos columnas ✓, Figura 23.1 completa con
su leyenda azul, Figura 23.2 con su leyenda, folio "148"
abajo a la derecha ✓.

**Corpus**: KillerPDF **91 limpio / 150 avisos / 69 falla**
(v0.30: 91/150/69) — **0 cambios de clase por archivo**.
py-pdf **17/24/0** (v0.30: 17/24/0) — **0
cambios de clase**. 0 pánicos/cuelgues. 0 .docx inválidos.
11 archivos con contadores distintos (solo párrafos, no
palabras: 4 pierden solo los dígitos de folio que ahora son
campos PAGE y UMURF tiene un guion de palabra partida de
menos, "increasing-" → "increasing", mismo conteo).
Tiempos: KillerPDF 47,1 s (v0.30: 8,8 s) y py-pdf 13,5 s
(v0.30: 4,7 s) — la subida es el pase de organización (la
detección de folios recorre los fragmentos de cada página
varias veces y las secciones a 2 columnas multiplican los
sectPr); el libro de 230 páginas sigue convirtiendo en
0,88 s. Queda como trabajo de rendimiento.

**Regresiones**: calificaciones **128/128 celdas idénticas**
al Word original verdadero, verificación 252 = 252;
simposio 4 tablas [4,9,16,5], verificación 603 = 603, 1 H1 /
2 H2 / 1 H3, idioma es-MX; evolución 66 títulos Heading 1,
2 formas nativas, 2 dibujos rasterizados, sin TOC, enlace
YouTube intacto, 14 media, 27 numPr; 004 LaTeX **2.603 =
2.603** sin los 4 folios (ahora campos PAGE); DOCX→PDF **7
páginas**; tabla-girada 2 tablas 3×2, 12 = 12; sin-bordes 3
tablas, 141 = 141; wmode-rotado 9 = 9 en orden; 027 exacto,
0 tablas, 96 párrafos; habibi-rotated 10 = 10; 23172 50 =
50; 57639 4 palabras; 017 exacto; los 2 /F0 a 12 pt con
aviso (2.903 B). Similitud por documento (método `<w:t>` vs
pdftotext -layout, igual que v0.20): simposio 98,86% (PDF
612, Word 607), evolución 95,13% (PDF 698, Word 678),
calificaciones 98,41% (PDF 252, Word 256; 128/128 celdas es
la medida autorizada), Cosmos 99,67% (PDF 57.276 sin folios,
Word 57.440; coincidentes 57.088 — sin ajustar por folios
sale 99,31% porque los 217 folios ya no son texto `<w:t>`,
sino campos PAGE; es el comportamiento correcto, igual que
en el simposio). Render LO: simposio 5 pp, evolución 25 pp,
calificaciones 1 p; Cosmos **318 pp** (430 en v0.30).

**Versión del reporte**: el encabezado del CLI dice v0.31. El
binario release queda en **9.122.936 B**: +51.424 B sobre la
v0.30 (+0,57%), sin dependencias nuevas; stripped 7.434.672 B
(lo que iría en la app). Código: 30.903 líneas. Límites que
quedan: la portada pliego (v0.32); el tiempo del corpus subió
(47,1 s y 13,5 s); la leyenda de la Figura 1.1 desborda 1–2
líneas el azul por abajo; el título de "Agradecimientos"
queda bajo la banda en vez de solapando su borde inferior a
la derecha; la columna de capítulo queda a la izquierda en
vez de centrada; las figuras se apilan en flujo en la columna
lateral en vez de sentarse junto al cuerpo (inherente al
modelo fluido de Word); tablas giradas de 1 fila o ralas →
párrafos; AES-256 (límite duro); Word real sin verificar
(queda pendiente ver el dropCap como capitular y el folio
par/impar en Word).

## Alcance de la v0.30 (PDF a Word: cuarto triaje del corpus — el tamaño de fuente ausente)

**Problema**: en v0.29 quedaban 2 archivos de estándares en FALLA
(71 en KillerPDF en total), los dos `T02-05-01_006_font-size-
operator-missing.pdf` (uno sintético y uno handbuilt): el operador
Tf trae el tamaño ausente (`/F0 . Tf`). La v0.26 decidió no
arreglarlos porque "cualquier tamaño sería inventar". Reconsiderado
con criterio: el tamaño NO es contenido — el texto "Hello
PDF-world!" existe y solo falta cómo se ve. Un tamaño de reserva
tomado del contexto no inventa palabras, y se avisa siempre en el
reporte. Si el arreglo moviera cualquier regresión o archivo del
corpus de clase, se revertía; no movió nada.

**Causa raíz** (`pdf_entrada.rs`): el `.` solo no se puede leer
como `f32`, así que el tokenizador lo emitía como
`Token::Palabra(".")`; la rama de operador desconocido del bucle de
ejecución vacía la pila de operandos, así que `/F0` se perdía antes
de que corriera el `Tf`, `e.fuente` quedaba en None y
`mostrar_texto` descartaba el texto. El tamaño no era el único
problema: la pila se vaciaba por el camino.

**Arreglo** (`pdf_entrada.rs` + `pdf_a_word.rs`, universal, nada
específico de un archivo, sin dependencias nuevas):

- **Tokenizador**: un `.` suelto (también `+.` y `-.`) ahora emite
  `Token::Numero(0.0)` — un número roto, nunca una palabra ni un
  operador; 0.0 es un operando degenerado seguro, nunca NaN.
- **Brazo `Tf` rehecho**: un tamaño es válido solo si es positivo
  y finito; un tamaño ausente o inválido (`.`, 0, negativo, NaN)
  usa el tamaño de reserva, mientras que un tamaño válido pero
  enorme (como el `/F0 36999999. Tf` del vecino 007) sigue su camino
  de siempre. El Tf de un solo operando mantiene la regla de la
  v0.28 (una sola fuente en la página).
- **Tamaño de reserva, en orden**: (a) `ultimo_tam_tf` — el último
  tamaño Tf válido del mismo stream de contenido (se guarda y se
  restaura alrededor de `ejecutar_forma`, porque un Form es otro
  stream); (b) `tamano_mas_frecuente_doc` — el tamaño más frecuente
  del documento, escaneando los streams de contenido de todas las
  páginas en busca de `/Nombre N Tf` con N > 0 finito, en cubetas
  de 0,5 pt (en empate gana el más pequeño), con caché perezosa: el
  escaneo solo corre cuando un Tf roto lo necesita, así que el
  camino común no lo paga; el escaneo se detiene en `BI` (los datos
  de una imagen en línea podrían fingir un Tf); (c) **12 pt**.
- **Fontanería**: `Interprete` gana `ultimo_tam_tf`,
  `paginas_doc: Vec<ObjectId>` (de las claves de
  `paginas_por_id`), `tamano_frecuente_doc` y
  `tamano_fuente_reserva: Vec<f32>`; el tamaño usado se agrega en
  `PaginaExtraida.tamano_fuente_reserva`, `PdfLeido.
  tamano_fuente_reserva` (por concatenación; también en el literal
  del retorno temprano de cifrado) y `ReporteConversion.
  tamano_fuente_reserva` (derivado de Default).
- **Aviso en el reporte** (`como_texto()`, tras el bloque SMask):
  "Tamaño de fuente ausente en el PDF, se usó 12 pt del contexto
  (operador Tf sin tamaño válido; 1 uso(s))" — tamaños
  deduplicados y ordenados, formato entero cuando es entero.
- **Cabecera CLI** v0.29 → v0.30 en `pdf_a_word.rs` (la única cadena
  de versión; Cargo.toml sigue en 0.1.0).

**Sintéticos de los peldaños** (PDFs construidos a mano, generador
en `/tmp/v030_gen.py`): (a) un stream con `/F0 18 Tf (Primero) Tj
/F0. Tf (Segundo) Tj` → los dos a **18.0 pt** con el aviso "se usó
18 pt"; (b) documento de 2 páginas, p1 `/F0 24 Tf`, p2 `/F0. Tf` →
la p2 a **24.0 pt** con el aviso "se usó 24 pt". (Los dos
fragmentos Tj en la misma línea se fusionan en una sola corrida
"PrimeroSegundo" — misma posición, sin movimiento entre ellos;
esperado.)

**Triaje** (solo medición, sin tocar el motor): de los 71 FALLA
que quedaban, 8 fuzz tienen el trailer/xref roto (5 "Invalid file
trailer", 3 "Tabla de objetos corrupta" según la v0.28). Medidos
uno por uno (palabras pdftotext, streams y operadores Tj):

| Archivo | pdftotext | Streams / Tj | Veredicto |
|---|---|---|---|
| 69857 | 0 palabras | 6 streams, 0 descomprimen, 0 Tj | Nada recuperable |
| 69913 | 0 palabras | stub de 918 B, sin /Type/Page, 0 Tj | Nada recuperable |
| 69977 | 0 palabras | 7 streams, 0 descomprimen, 0 Tj | Nada recuperable |
| 70306b | 0 palabras | 24 streams, 13 descomprimen, **571 Tj** ("a1", "a2"…) | Texto real, pero el trailer /ID está corrupto (NUL + basura, startxref -254194543047): falla en la carga |
| 71624 | 0 palabras | 14 streams, 3 descomprimen, 3 Tj ("Potato 0/26/27") | Texto real, pero el dict del trailer está entreverado con basura de otros objetos: falla en la carga |
| 23642-mod | 0 palabras | 10 streams, 2 descomprimen, 0 Tj (solo fragmentos "en") | ~Nada (sin palabra `trailer`) |
| 28262 | 0 palabras | 86 streams, 36 descomprimen, 35 Tj ("Potato 12-16") | Texto real, pero **/Encrypt 135 0 R** y lopdf entra en pánico (atrapado como "tabla de objetos corrupta") |
| 71689 | 0 palabras | 13 streams, 2 descomprimen, 1 Tj (solo metadatos/"en") | ~Nada (sin palabra `trailer`) |

**No hay clase recuperable**: los 3 archivos con texto real
(70306b, 71624, 28262) fallan en la carga con tres corrupciones
distintas del trailer/xref, y la reparación completa
(`reparar_pdf`, v0.16 — reescanea objetos, reconstruye xref y
trailer, busca /Root por escaneo del trailer o del catálogo) ya
apunta exactamente a esa clase y sigue fallando en ellos;
averiguar por qué lopdf rechaza la salida reparada sería una
investigación nueva, no una clase clara. Los otros 5 no traen texto
legible por ninguna medida.

**Corpus**: KillerPDF 91/150/69 (71 → 69: exactamente los 2, 0
adversos), py-pdf 17/24/0 sin cambios. Los 2 estándares 006
convierten 2 = 2 (2.903 B cada uno, a 12 pt; el sano a 36 pt sale
2.915 B; la variante de control a 12 pt también da 2.903 B). El
vecino 007 (`/F0 36999999. Tf`) no cambia (AVISOS, 2.914 B).
Anclas intactas: T02-03_007 2.931 B, T03_007 2.915 B, los 82
archivos a 2.915 B de la v0.29 siguen a 2.915 B. Diffs de bytes con
la misma clase (268346 +4, list-of-uri-actions-with-base -1,
2501.02569v2 +3, 2501.02683v2 +1, PagePosition_any_rest -1, GeoTopo
±15/+6) son el ruido conocido de orden de rId: dos corridas del
mismo binario dan 75.039 frente a 75.043 B (268346) y 6.950.680
frente a 6.950.687 B (GeoTopo) con document.xml idéntico.
Similitudes intactas (simposio 98,86%, evolución 95,13%,
calificaciones 98,41% con 128/128 celdas, Cosmos 99,67%); Cosmos
sigue en 430 pp en LibreOffice, evolución en 25 pp. Tiempos:
KillerPDF 8,8 s (v0.29: 8,9 s), py-pdf 4,7 s (v0.29: 4,6 s).
Binario 9.071.512 B; fuente 29.982 líneas; registro 20 pp (misma
variación de paginación del render que en v0.25–v0.29; contenido
completo verificado, 13 secciones).

**Quedan**: 69 fallos del corpus (la mayoría sin contenido
recuperable; los 8 fuzz con trailer/xref rotos no tienen clase
recuperable); tablas giradas de 1 fila o ralas → párrafos; AES-256
(límite duro); Word real sin verificar.

## Alcance de la v0.29 (PDF a Word: tercer triaje del corpus — el árbol de páginas roto)

**Problema**: en v0.28 quedaban 7 archivos de estándares en FALLA
(79 en KillerPDF en total, 72 de ellos fuzz). Medidos uno por uno,
5 tenían el árbol de páginas roto pero la página, el contenido y
los recursos intactos, y 1 más tenía la página que falta con su
stream y sus recursos huérfanos. Los 2 restantes son los dos
`/F0. Tf` (tamaño de fuente ausente: cualquier tamaño sería
inventado y siguen fallando a propósito).

**Triaje** (los 7, todos "Hello PDF-world!"):

| Archivo | Defecto | pdftotext |
|---|---|---|
| T02-01_001 | Sin catálogo (trailer /Root a un objeto que no existe) | 0 palabras |
| T02-01_003 | Catálogo sin /Pages | 0 palabras |
| T02-02_001 | Nodo /Pages que falta (la página cuelga de un /Parent inexistente) | 0 palabras |
| T02-02_005 | /Pages sin /Kids (Count 1, sin hijos) | 0 palabras |
| T02-03_006 | Página que falta (Kids [2 0 R] colgando; stream y recursos huérfanos) | 0 palabras |
| T02-05-01_006 ×2 | `/F0. Tf` (falta el tamaño de fuente) | 2 palabras |

**Arreglo** (`pdf_entrada.rs`, universal, nada específico de un
archivo):

- **Páginas huérfanas** (`paginas_huerfanas`, llamada desde
  `paginas_documento`): si el camino normal (lopdf, luego caminar
  el árbol a mano) no da ninguna página, los objetos página se
  recogen directamente por su `/Type /Page` (o por /Contents con
  /MediaBox o /Resources, la misma regla de hoja del camino manual
  de la v0.26), ordenados por número de objeto. Solo corre cuando
  el camino normal da cero páginas, así que no cambia nada en los
  archivos que ya funcionan. Recupera T02-01_001, T02-01_003,
  T02-02_001 y T02-02_005 (2 = 2 palabras cada uno).
- **Página reconstruida** (`inyectar_pagina_huerfana`): si sigue sin
  haber páginas, y hay exactamente un stream huérfano con texto
  (criterio v0.28) y un dict de recursos en el archivo, se crea el
  dict página en el id que /Kids referencia (o en max+1 si no hay
  referencia colgando), con /MediaBox Carta por defecto (el que usa
  un visor cuando falta) y los recursos del archivo. No inventa
  contenido, solo el marco que falta para leer el que ya existe.
  Se llama en la rama de reparación de la carga y tras la carga
  (cubre también la carga estricta y el reintento). Recupera
  T02-03_006 (2 = 2; sección Carta 612×792). No toca la fuente por
  defecto ni el reintento de reparación (lección de la v0.28).

**De paso**: 3 fuzz (17630 "MMType1 font", 30507 "Potato
21/25/27/28" 8 = 8, 37740 "Potato 1" 2 = 2) y el 017 de py-pdf
(3 pp, 170 objetos recuperados, 356 palabras extraídas con su
fuente sin ToUnicode — el texto sale con la codificación rota del
original, avisado en el reporte — y 182 dibujos rasterizados):
py-pdf llega a 0 fallos.

**Corpus**: KillerPDF 91/148/71 (79 → 71), py-pdf 17/24/0 (1 → 0),
0 cambios adversos por archivo; T02-03_007 y T03_007 intactos
(2 = 2; 2.931 y 2.915 B, exactos). Similitudes intactas (simposio
98,86%, evolución 95,13%, calificaciones 98,41% con 128/128
celdas, Cosmos 99,67%); Cosmos sigue en 430 pp en LibreOffice,
evolución en 25 pp. Binario 9.049.240 B; fuente 29.796 líneas;
registro 20 pp (misma variación de paginación del render que en
v0.25–v0.28; contenido completo verificado).

**Quedan**: 71 fallos del corpus (la mayoría sin contenido
recuperable; solo 2 traen palabras legibles: los `/F0. Tf`, que no
se inventan); tablas giradas de 1 fila o ralas → párrafos; AES-256
(límite duro); Word real sin verificar.

## Alcance de la v0.28 (PDF a Word: segundo triaje del corpus — operadores de texto rotos + páginas vacías del Cosmos)

**Problema**: en v0.27 el corpus KillerPDF tenía 89 archivos en
FALLA. El triaje v0.26 los midió con pdftotext (91 con 0 palabras),
pero pdftotext mismo falla en archivos que el motor ya repara, así
que esta vez se re-midieron con el propio binario v0.27 y se
agruparon por el motivo del reporte: 32 "reparación completa sin
páginas", 31 "reparación completa imposible", 18 "la reparación no
recuperó contenido legible", 5 "Invalid file trailer", 3 "tabla de
objetos corrupta". Solo 2 de los 89 traen palabras según pdftotext
(los dos `/F0. Tf`, tamaño de fuente ausente: cualquier tamaño
sería inventado y siguen fallando a propósito).

**Clase recuperable** (`pdf_entrada.rs`): los 18 de "sin contenido
legible" — 12 son pruebas sintéticas "Hello PDF-world!" con una
sola cosa rota cada una, y se arreglan todas en Rust, de forma
universal (nada específico de un archivo):

- **Tf sin nombre** (`36. Tf`): si la página tiene una sola fuente,
  es esa sin ambigüedad.
- **Nombre de fuente desconocido** (`/F3 36. Tf`): si la página
  tiene una sola fuente, se usa esa; si no trae ninguna, una
  Times-Roman por defecto con métricas reales (`anchos_base14`) y
  WinAnsi — sin ella el texto se descartaba entero.
- **Dict /Font huérfano**: la página no trae /Resources pero el
  documento tiene un dict de fuentes suelto; si hay exactamente uno,
  se usa como tabla de fuentes de la página.
- **Tf sin operador** (`/F0 36.`): el Tj busca la cadena en cualquier
  posición de la pila y el par (nombre, tamaño) pendiente antes de
  ella fija la fuente.
- **Falta el paréntesis de apertura** (`Hello PDF-world!) Tj`): las
  palabras llegan como operadores desconocidos; se guardan en un
  búfer (tope 16, se vacía en cada operador conocido) y el Tj
  siguiente las muestra unidas con espacios. Los operadores
  desconocidos de un PDF válido (d, J, j, M, ri, i, BX, EX, MP, DP)
  se descartan como siempre: el búfer solo se consume cuando el Tj
  no trae su propia cadena, así que un archivo válido no cambia.
- **Falta el paréntesis de cierre** (`(Hello PDF-world! Tj`): la
  cadena sin cerrar se corta en el primer salto de línea y el
  tokenizador se rebobina hasta el operador (`Tj`, `TJ`, `'`, `"`)
  para que se ejecute, o tras la línea para que el ET siguiente la
  muestre (con sus escapes reprocesados).
- **Corchetes en vez de paréntesis** (`[Hello PDF-world!] Tj`): el
  Tj acepta un array de palabras (unidas con espacios) y el TJ
  acepta palabras sueltas en su array, con avance por métricas.
- **Falta el operador Tj** (`(Hello PDF-world!)` y luego ET): una
  cadena suelta como único operando antes del ET se muestra tal cual.
- **Falta la palabra `stream`**: `dict_y_stream` la detecta (dict
  con /Length directo que coincide con la longitud real medida,
  ±2) y `reparar_longitudes` la inserta antes de los datos.
- **Página sin /Contents**: si hay exactamente un stream huérfano
  con pinta de contenido (sin /Subtype ni /Length1, descomprime a
  texto con BT y Tj/TJ) y no es el /Contents de ninguna página, es
  el de esta página.

**La fuente por defecto no tapa la reparación** (`pdf_entrada.rs`):
al probar el arreglo apareció que T03_007 pasaba de AVISOS a
LIMPIO con la fuente equivocada (Times New Roman en vez de la
real): la fuente por defecto recuperaba el texto en la primera
pasada y apagaba el reintento de reparación (v0.17), que era el
que recuperaba la fuente real. Ahora la página marca
`uso_fuente_defecto` y el reintento sigue corriendo: si la
reparación recupera contenido legible se queda la versión
reparada (fuente real + aviso honesto); si no, se queda el
texto con la fuente por defecto (mejor que nada). T03_007 vuelve
a su comportamiento v0.27 exacto (2.915 B, mismo aviso).

**Verificación**: los 10 archivos objetivo convierten con
**2 = 2 palabras ("Hello PDF-world!")**; los dos `/F0. Tf`
siguen fallando como deben. Corpus: KillerPDF **91/140/79**
(9,1 s → 8,5 s), py-pdf **17/23/1**, 4,4 s. Cambios de clase:
**10 FALLA → AVISOS** (los objetivos) y **1 LIMPIO → AVISOS**
(T02-03_007: en v0.27 salía LIMPIO con **0 párrafos** — el texto
se perdía en silencio; en v0.28 trae 1 párrafo, 2 = 2, con el
aviso honesto de la xref). Quedan 79 fallos (72 fuzz, 7
standards): la mayoría sin contenido recuperable; los 6 fuzz
de "sin contenido legible" son basura binaria o un dígito
suelto en un AcroForm corrupto. Regresiones intactas
(calificaciones 128/128, 252 = 252; simposio 603 = 603, 4 tablas
[4,9,16,5]; evolución 66 títulos, 27 numPr, 14 media; 004
2.603 = 2.603; DOCX→PDF 7 páginas; tabla-girada 2 tablas 3×2,
12 = 12; sin-bordes 3 tablas, 141 = 141; wmode-rotado 9 = 9 en
orden; 027 exacto, 0 tablas, 96 párrafos; habibi-rotated
10 = 10; 23172 50 = 50; 57639 4 palabras); similitudes intactas
(98,86% / 95,13% / 98,41% / 99,67%, la del Cosmos medida con
pdftotext -layout como en v0.27); libro 430 pp en LO, evolución
25 pp (igual que v0.27). Binario 9.033.600 B (+0,19%; sin
símbolos 7.360.816 B). Fuente 29.734 líneas. Sin dependencias
nuevas.

**Páginas vacías del Cosmos en LibreOffice**: de las 82 vacías
(0 palabras) del render LO, 44 son páginas de figuras con
imagen raster (fieles), 34 tienen contenido visible no textual
(en su mayoría la misma foto CMYK que LO pinta como rectángulo
azul sólido — quirk del render, no del motor; Word la muestra
bien) y **5 son de verdad blancas** en el render: 263, 299, 336,
356, 427. Las 5 comparten el mecanismo: folio al final de la
página anterior + párrafo vacío con salto de página + párrafo
con foto lateral anclada de 205×475 pt (`wp:anchor`,
`relativeFrom="page"`). Se reprodujo en un docx mínimo (mini3:
ventana de 30 elementos, página en blanco en la 3) y se
comprobó que mover el salto de `w:br type="page"` a
`pageBreakBefore` en el párrafo siguiente NO lo arregla: es
paginación de LibreOffice del marco anclado tras una página
llena, no del motor. Cambiar el modelo de anclaje (a imagen en
línea o a posición relativa al párrafo) arriesgaría el diseño
real en Word por 5 páginas cosméticas en LO, así que **no se
toca el motor en este punto**. La prueba decisiva sigue siendo
Word en el teléfono.

**Versión del reporte**: el encabezado del CLI dice v0.28. El
binario creció un 0,19% sobre v0.27.

**Límites**: quedan 79 fallos del corpus (la mayoría sin
contenido recuperable; solo 2 traen palabras legibles según
pdftotext y son los `/F0. Tf`, que no se inventan); las tablas
giradas de 1 fila o ralas se degradan a párrafos; AES-256
(límite duro); las 5 páginas blancas del Cosmos en LO son un
quirk de paginación de LibreOffice (sin verificar en Word);
Word real sin verificar.

## Alcance de la v0.27 (PDF a Word: huecos entre dibujos en línea)

**Problema**: la v0.22 dejó la portada del Cosmos lado a lado
(panel gris C6CFCF + foto, 280×281 pt cada una, hueco real de
20 pt) en un solo párrafo con una forma nativa + una imagen en
línea, pero los dibujos en línea salían pegados: en Word el
hueco se cerraba. Medido en v0.26 en el render de LibreOffice
(píxel a píxel a 150 PPP): panel hasta 279,4 pt, foto desde
279,8 pt — hueco **0,0 pt**.

**Hueco medido** (`reconstruccion.rs`, `ElementoFila`): cada
elemento de una fila lleva en `hueco_antes_pt` la distancia
medida del PDF entre su borde izquierdo y el borde derecho del
anterior (0 si se tocan o se solapan). Se calcula al armar la
fila (`fila_con_huecos`: empareja cada elemento con su x del
PDF, ordena por x y mide) y al fusionar la forma en la banda
(`fusionar_forma_en_banda`); es universal, no solo de la
portada: cualquier fila de imágenes lado a lado conserva sus
huecos. Umbral de emisión: 2 pt.

**Espacio con ancho medido** (`docx_salida.rs`): antes de cada
elemento con hueco ≥ 2 pt, el escritor emite una corrida de
espacio con ancho medido: un espacio en Calibri 10pt (la
fuente por defecto del documento, `sz 20`) mide ~1,36pt y el
resto va en `w:spacing` (vigésimas de punto; 20 pt → 364),
que Word aplica tras cada carácter. Si el elemento se recorta
al ancho útil, el hueco se escala con el mismo factor. La
corrida lleva su fuente fijada (Calibri) para que el ancho
del espacio no dependa del estilo del párrafo.

**Verificación**: la portada pasa de 0,0 pt a **20,6 pt
medidos en el render de LibreOffice** (objetivo: 20 pt;
+0,6 pt es error de rasterizado y anti-aliasing), uniforme en
las 27 filas muestreadas, con la portada en la página 1. En
el libro salen 67 huecos (el mayor, 203,6 pt, entre dos
imágenes de la misma banda); la evolución trae 2 (6,0 pt
cada uno); el simposio y las calificaciones no tienen filas
con hueco. La primera medición por píxeles dijo 0 pt en
ambas versiones — el borde anti-aliased del panel (1–2 px)
engañaba al detector; con rachas de 3 píxeles la medida
salió limpia. Regresiones intactas (calificaciones 128/128,
252 = 252; simposio 603 = 603, 4 tablas [4,9,16,5]; evolución
66 títulos, 27 numPr, 14 media; 004 2.603 = 2.603; DOCX→PDF
7 páginas; tabla-girada 2 tablas 3×2, 12 = 12; sin-bordes 3
tablas, 141 = 141; wmode-rotado 9 = 9 en orden; 027 exacto,
0 tablas, 96 párrafos; habibi-rotated 10 = 10; 23172 50 = 50;
57639 4 palabras); similitudes intactas (98,86% / 95,13% /
98,41% / 99,67%); libro 430 pp en LO, evolución 25 pp
(igual que v0.26). Corpus: KillerPDF **92/129/89**, 9,1 s;
py-pdf **17/23/1**, 4,4 s; 0 cambios de clase por archivo
(solo 017 falla en py-pdf). Binario 9.016.128 B (+0,07%;
sin símbolos 7.347.152 B). Fuente 29.116 líneas. Sin
dependencias nuevas.

**Versión del reporte**: el encabezado del CLI dice v0.27. El
binario creció un 0,07% sobre v0.26.

**Límites**: el hueco se verifica en el render de
LibreOffice; en Word real depende de que Word aplique
`w:spacing` tras el último carácter de la corrida
(comportamiento estándar, sin verificar en Word todavía);
quedan 89 fallos del corpus (la mayoría sin contenido
recuperable), las tablas giradas de 1 fila o ralas se
degradan a párrafos; AES-256 (límite duro); Word real sin
verificar.

## Alcance de la v0.26 (PDF a Word: triaje de los fallos del corpus — archivos dañados)

**Problema**: en v0.25 el corpus KillerPDF tenía 110 archivos en
FALLA. Antes de tocar código se clasificaron por causa raíz: 91
no tenían ni una palabra legible según `pdftotext` (nada que
salvar: la mayoría son stubs de menos de 1 KB o basura binaria
sin texto ni imágenes) y solo 18 traían texto. El arreglo fue a
la puerta de entrada: la reparación rechazaba los archivos con
la cabecera dañada antes de intentarlo (`reparar_pdf` pedía
`%PDF-` en el offset 0).

**Cabecera tolerante** (`pdf_entrada.rs`, `normalizar_cabecera`):
busca `%PDF` en los primeros 1024 bytes y reescribe la línea
(basura antes, sin guion, con otro carácter, sin «PDF» o sin
línea de cabecera) o antepone una cabecera si el archivo trae
objetos; solo corre en el camino de reparación y la guarda de
contenido de la v0.19 sigue aplicando.

**/Length con decimales** (`valor_length`): `/Length 61.5` se
leía como 61 y el parche dejaba «.5», así que lopdf seguía
rechazando el stream; ahora el rango cubre la fracción y se
reescribe entero (T02-05-01_015).

**endstream que falta** (`longitud_stream_sin_endstream`): si el
stream llega hasta `endobj` sin `endstream`, se inserta el que
falta y se corrige el /Length (T02-05-01_014).

**Tj sin BT** (`ejecutar_operador`): un Tj/TJ fuera de un objeto
de texto abre un objeto implícito con la matriz identidad
(T02-05-01_001 y _003; en un PDF válido los Tj siempre van
dentro de BT/ET, así que no cambia nada en los archivos que
funcionan).

**Árbol de páginas a mano** (`paginas_documento`): cuando lopdf
no ve páginas por falta de /Type (T02-03_001, T02-01_005 ×2) o
por basura en el dict del catálogo, el árbol se camina a mano
aceptando como página cualquier hoja con /Contents, /MediaBox o
/Resources; el catálogo se busca por escaneo de bytes si lopdf
no lo lee, y las /Kids se rescatan por escaneo con guarda de
delimitador si una entrada rota rompe la matriz entera (qpdf
57639: la entrada «3\xa4\x00\x02\x004 0 R» rompía el dict del
nodo /Pages; ahora se recuperan 5 páginas y 4 palabras, «Potato
26» y «Potato 29», con el aviso grande de la v0.19). Guardas
contra ciclos y profundidad ≤ 64.

**Tope de seguridad**: la xref reconstruida se topa en 200.000
objetos (`MAX_OBJETOS_XREF` en `reparar_pdf`) — sin él, los dos
fuzz con números de objeto absurdos (2.147.483.647 y
147.483.647) hacían una tabla de ~43 GB y mataban el proceso
por memoria al dejar pasar la cabecera dañada; ahora fallan
limpio.

**No arreglado, a propósito**: el tamaño de fuente que falta
(`/F0 . Tf` en T02-05-01_006 ×2) no se inventa — cualquier
tamaño sería adivinar — y T02-05-01_005/011 no tienen palabras
legibles en `pdftotext` y la guarda los rechaza como
corresponde.

**Verificación**: 21 archivos de falla a avisos en KillerPDF
(110 → 89; entre ellos el documento real qpdf 23172, 30
páginas, 50 = 50 palabras, y el sample-corrupted, 6 páginas),
0 cambios adversos, 0 pánicos, 0 colgados, 0 .docx inválidos;
py-pdf 17/23/1 sin cambios de clase (GeoTopo: 31.956 palabras
en el Word, igual que en v0.25; la diferencia de ±10 B en
`docx_bytes` es el ruido preexistente de orden de `rId`); 5
archivos que ya avisaban y salían casi vacíos ahora traen su
«Hello PDF-world!» (T02-01_002, T02-03_002, T03_006, T04_011,
T04_014). Regresiones intactas (calificaciones 128/128,
252 = 252; simposio 603 = 603, 4 tablas [4,9,16,5]; evolución
66 títulos, 27 numPr, 14 media; 004 2.603 = 2.603; DOCX→PDF 7
páginas; tabla-girada 2 tablas 3×2, 12 = 12; sin-bordes 3
tablas, 141 = 141; wmode-rotado 9 = 9 en orden; 027 exacto,
0 tablas, 96 párrafos; habibi-rotated 10 = 10); similitudes
intactas (98,86% / 95,13% / 98,41% / 99,67%); libro 430 pp en
LO (igual que v0.25), evolución 25 pp. Corpus: KillerPDF
**92/129/89**, 8,1 s; py-pdf **17/23/1**, 4,4 s. Binario
9.009.760 B (+0,33%; sin símbolos 7.342.320 B). Fuente 29.011
líneas. Sin dependencias nuevas.

**Versión del reporte**: el encabezado del CLI dice v0.26. El
binario creció un 0,33% sobre v0.25.

**Límites**: quedan 89 fallos (la mayoría sin contenido
recuperable; solo 2 traen palabras legibles: el tamaño de
fuente que falta, que no se inventa); las tablas giradas de 1
fila o ralas se degradan a párrafos; AES-256 (límite duro);
truncado sin endstream; Word real sin verificar.

## Alcance de la v0.25 (PDF a Word: WMode + /Rotate)

**Problema**: la v0.17 cerró el texto vertical WMode en
páginas sin girar (sintético 3 = 3) y las v0.23–v0.24 las
tablas en páginas giradas, pero la combinación — texto
vertical WMode en una página con `/Rotate 90` o `270` —
seguía pendiente. Medido en v0.24 con el sintético nuevo
`prueba/v025/wmode-rotado.pdf` (3 páginas, 9 palabras: dos
columnas verticales “ABC” a la derecha y “DEF” a la
izquierda más una línea horizontal, en `/Rotate 90`,
`/Rotate 270` y sin girar): la página 90 salía **DEF,
ABC** — el orden al revés — porque `girar_pagina_a_visual`
componía el ángulo (90° + 270° = 360° → 0°) y la columna
caía en el camino normal, que ordena las líneas por y
creciente (la columna izquierda primero). La 270 salía
bien (ABC, DEF) y el control sin girar también (Horizontal,
ABC, DEF, como en v0.17). La causa es solo el orden: el
contenido (9 = 9) y la orientación ya eran correctos.

**Corrección (`pdf_entrada.rs`, `reconstruccion.rs`)**: en
`girar_pagina_a_visual`, un fragmento vertical (WMode 1)
en página girada 90/270 ya no compone el ángulo a 0°: se
mantiene en el camino de rotados con `angulo = 90`, con
`x` = la columna en espacio del autor (la clave con la que
`reconstruir_rotados` ordena las columnas de derecha a
izquierda) e `y` = la posición de la columna en pantalla.
Los fragmentos de una misma columna comparten x e y, así
que el orden dentro de la columna es el del flujo de
contenido. Y en el sitio de llamada de la sonda, los
verticales se apartan de `tabla_en_rotados` (sus
coordenadas híbridas se traspondrían mal y una columna
vertical nunca es celda de tabla): la sonda solo exige que
TODOS los rotados no verticales queden en la tabla, y los
verticales se reconstruyen por su lado. Sin esa partición,
una página con tabla girada + texto vertical perdería la
tabla. El camino con `/Rotate 180` no se toca.

**Verificado**: sintético wmode-rotado 9 = 9 con **ABC,
DEF en orden en las 3 páginas** (90, 270 y control);
vertical-wmode v017 sigue 3 = 3; tabla-girada v019 sigue
en 2 tablas 3×2 idénticas (12 = 12);
tabla-girada-sin-bordes v024 sigue en 3 tablas exactas
(141 = 141); 027 en su comportamiento exacto (0 tablas, 96
párrafos, 80 palabras); habibi-rotated 10 = 10.
Regresiones intactas (calificaciones 128/128, 252 = 252;
simposio 603 = 603, 4 tablas [4,9,16,5]; evolución 66
títulos, 27 numPr, 14 media; 004 2.603 = 2.603; DOCX→PDF 7
páginas). Similitud por documento (método `<w:t>` vs
pdftotext -layout, igual que v0.20): simposio 98,86% (PDF
612, Word 607), evolución 95,13% (PDF 698, Word 678),
calificaciones 98,41% (PDF 252, Word 256; 128/128 celdas
es la medida autorizada), Cosmos 99,67% (PDF 57.772, Word
57.653). Render LO: simposio 5 pp, evolución 25 pp,
calificaciones 1 p; Cosmos 430 pp (igual que v0.24).
KillerPDF **92/108/110**, 8,4 s, 0 cambios de clase por
archivo; py-pdf **17/23/1**, 4,5 s. Los 9 archivos con
±1–3 B de diferencia en `docx_bytes` tienen el
`document.xml` idéntico entre dos corridas del mismo
binario: el mismo ruido preexistente de orden de `rId` que
en v0.23 (el mismo binario sobre 268346.pdf da 75.045 y
75.044 B con el mismo `document.xml`).

**Versión del reporte**: el encabezado del CLI dice v0.25. El
binario release queda en **8.980.224 B**: +832 B sobre la
v0.24 (+0,01%), sin dependencias nuevas; stripped 7.321.360 B
(lo que iría en la app). Código: 28.679 líneas. Límites que
quedan: las tablas giradas de 1 fila, con más de 1/3 de
celdas vacías o con una columna rala se degradan a párrafos
(umbrales estrictos de la sonda, deliberados); AES-256
(límite duro); archivo truncado en mitad del stream (sin
`endstream`) no reparable; Word real sin verificar.

## Alcance de la v0.24 (PDF a Word: tablas giradas sin bordes)

**Problema**: la v0.23 cerró las tablas giradas con bordes,
pero la sonda `tabla_en_rotados` exigía al menos una regla
horizontal y una vertical cruzando el bbox del texto, así que
las tablas giradas sin bordes seguían degradándose a párrafos
(el detector por alineación no corría sobre rotados). El
sintético nuevo `prueba/v024/tabla-girada-sin-bordes.pdf` (5
páginas, 141 palabras: control sin girar, tabla 2×3 girada,
prosa girada de 1 columna, prosa girada de 2 columnas, tabla
3×4 girada) daba en v0.23 solo 1 tabla (el control) y 141 =
141 palabras.

**Corrección (`reconstruccion.rs`)**: la guarda de bordes de
`tabla_en_rotados` pasa a ser un flag (`con_bordes`): sin
bordes se pasan las reglas vacías a `region_a_tabla`, que
parte las filas por hueco vertical (camino v0.1) y marca
`con_bordes=false`, así que la tabla sale sin rejilla
dibujada. La densidad de la v0.23 (≥2 filas, ≥2/3 de celdas
llenas) no basta sola — una página con un título centrado
entre líneas de prosa da 4/6 celdas llenas (3 filas × 2
columnas) y pasaría — así que se añade una **guarda de
flujo** (solo sin bordes): al menos 2 columnas con texto en
el 40% o más de las filas (encabezado incluido, con
`Celda::tiene_texto()`). Una tabla real sin bordes tiene
todas sus columnas con flujo; una columna rala es un adorno,
no una columna. El camino con bordes no cambia (misma
densidad, sin guarda de flujo).

**Verificado**: sintético tabla-girada-sin-bordes 141 = 141,
**3 tablas exactas** (2×3, 2×3 y 3×4 con el contenido
idéntico al original) y la prosa girada de 1 y 2 columnas
sigue como párrafos (el orden de la prosa girada es el
preexistente de `reconstruir_rotados`, idéntico en v0.23 y
v0.24); tabla-girada v019 sigue en 2 tablas 3×2 idénticas
(12 = 12); 027 en su comportamiento exacto (0 tablas, 96
párrafos, 80 palabras). Regresiones intactas (calificaciones
128/128, 252 = 252; simposio 603 = 603, 4 tablas [4,9,16,5];
evolución 66 títulos, 27 numPr, 14 media; 004 2.603 = 2.603;
DOCX→PDF 7 páginas). Similitud por documento (método
`<w:t>` vs pdftotext -layout, igual que v0.20): simposio
98,86% (PDF 612, Word 607), evolución 95,13% (PDF 698,
Word 678), calificaciones 98,41% (PDF 252, Word 256; 128/128
celdas es la medida autorizada), Cosmos 99,67% (PDF 57.772,
Word 57.653). Render LO: simposio 5 pp, evolución 25 pp,
calificaciones 1 p; Cosmos 430 pp (igual que v0.23).
KillerPDF **92/108/110**, 8,4 s, 0 cambios de clase por
archivo; py-pdf **17/23/1**, 4,5 s. Los 7 archivos con
±1–6 B de diferencia en `docx_bytes` tienen el
`document.xml` idéntico entre dos corridas del mismo
binario: el mismo ruido preexistente de orden de `rId` que
en v0.23 (el mismo binario sobre 2501.05722v1 da 167.430 y
167.432 B con el mismo `document.xml`).

**Versión del reporte**: el encabezado del CLI dice v0.24. El
binario release queda en **8.979.392 B**: +1.936 B sobre la
v0.23 (+0,02%), sin dependencias nuevas; stripped 7.322.000 B
(lo que iría en la app). Código: 28.648 líneas. Límites que
quedan: las tablas giradas de 1 fila, con más de 1/3 de
celdas vacías o con una columna rala se degradan a párrafos
(umbrales estrictos de la sonda, deliberados); el hueco de
20 pt de la portada se cierra en Word; quedan 34 tablas en
el libro (reales + figura/leyenda); WMode + `/Rotate`
combinados puede ordenarse mal; AES-256 (límite duro);
archivo truncado en mitad del stream (sin `endstream`) no
reparable; Word real sin verificar.

## Alcance de la v0.23 (PDF a Word: tablas en páginas giradas)

**Problema**: diagnosticado en la v0.19 y pendiente desde
entonces: en una página con `/Rotate 90`, una tabla con
bordes se degradaba a párrafos. El sintético
`prueba/v019/tabla-girada.pdf` (tabla 2×3 con bordes, una
página sin girar y una con `/Rotate 90`) daba 12 = 12
palabras y solo 1 tabla (la sin girar). Causa medida en
v0.19: `girar_pagina_a_visual` rota bien las reglas, pero
`region_a_tabla` fusiona los segmentos porque los anchos de
fragmento (`f.ancho`, la longitud de la cadena) solapan las
columnas transpuestas ("Luis" 605..630, "Ana" 625..650,
"Nombre" 645..685) y cada línea queda con un solo segmento
(`usadas.len() < 2`). El primer intento de esta ronda
(`ancho_en_x` vertical en `segmentos_de_linea` + 4 sitios de
`region_a_tabla`) no movió nada y se revirtió entero.

**Corrección (`reconstruccion.rs`)**: nueva sonda
`tabla_en_rotados`, solo en páginas con `/Rotate 90/270` y
solo sobre los fragmentos ya clasificados como rotados:
transpone la geometría a espacio de autor (rot 90:
`(x,y)→(y,H−x)`; rot 270: `(x,y)→(W−y,x)`), transpone las
reglas igual, y llama a `region_a_tabla` con esa geometría;
solo se acepta `DestinoRegion::Tabla` y solo si TODOS los
rotados de la página quedan dentro de la tabla (si no,
párrafos como antes). Guardas: al menos una regla horizontal
y una vertical cruzando el bbox del texto; ninguna línea con
marcador de lista; rellenos/degradados vacíos. **Guarda de
densidad**: el primer prototipo convertía en tabla las
etiquetas de esquina de `027-cropped-rotated-scaled` (sus
rectángulos de color `re … B` aportan bordes trazados y las
marcas se alinean en filas/columnas: una (4,3) con 6/12
celdas llenas y una (1,2) de una sola fila) — ahora se
exigen ≥2 filas y ≥2/3 de las celdas con texto; si no,
párrafos como en v0.22. El umbral es deliberadamente
estricto: fallar aquí solo degrada a párrafos, no rompe nada.

**Verificado**: sintético tabla-girada 12 = 12, **2 tablas
3×2 idénticas** (la girada con la misma orientación de autor
que la de control: Nombre/Valor, Ana/Diez, Luis/Veinte);
027 vuelve a su comportamiento v0.22 exacto (0 tablas, 96
párrafos, 80 palabras). Regresiones intactas (calificaciones
128/128, 252 = 252; simposio 603 = 603, 4 tablas [4,9,16,5];
evolución 66 títulos, 27 numPr; 004 2.603 = 2.603; DOCX→PDF
7 páginas). Similitud por documento (método `<w:t>` vs
pdftotext -layout, igual que v0.20): simposio 98,86% (PDF
612, Word 607), evolución 95,13% (PDF 698, Word 678),
calificaciones 98,41% (PDF 252, Word 256; 128/128 celdas es
la medida autorizada), Cosmos 99,67% (PDF 57.772, Word
57.653). Render LO: simposio 5 pp, evolución 25 pp,
calificaciones 1 p; Cosmos 430 pp (igual que v0.22).
KillerPDF **92/108/110**, 10,7 s, 0 cambios de clase por
archivo; py-pdf **17/23/1**, 6,1 s. Los 9 archivos con
±1–7 B de diferencia en `docx_bytes` no tienen páginas
giradas y su `document.xml` es idéntico: es ruido
preexistente del orden de los `rId` en
`document.xml.rels` (dos corridas del mismo binario sobre
el mismo PDF dan 75.037 y 75.045 B con el mismo
`document.xml`).

**Versión del reporte**: el encabezado del CLI dice v0.23. El
binario release queda en **8.977.456 B**: +8.024 B sobre la
v0.22 (+0,09%), sin dependencias nuevas; stripped 7.320.944 B
(lo que iría en la app). Código: 28.607 líneas. Límites que
quedan: las tablas giradas de 1 fila o con más de 1/3 de
celdas vacías se degradan a párrafos (umbral estricto de la
sonda); las tablas giradas SIN bordes siguen sin detectarse
(el detector por alineación no corre sobre rotados); el hueco
de 20 pt de la portada se cierra en Word; quedan 34 tablas en
el libro (reales + figura/leyenda); WMode + `/Rotate`
combinados puede ordenarse mal; AES-256 (límite duro);
archivo truncado en mitad del stream (sin `endstream`) no
reparable; Word real sin verificar.

## Alcance de la v0.22 (PDF a Word: la portada lado a lado y las tablas que eran texto corrido)

**Problema**: la v0.21 dejó 2 límites medidos en el mismo
libro, "Un viaje al Cosmos": (1) **las dos mitades de la
portada se apilaban en vertical** (panel gris C6CFCF y foto,
280×281 pt cada una) y ocupaban las LO pp. 1–2; (2) **95
tablas** quedaban en el libro, la mayoría texto corrido
disfrazado de tabla.

**Portada lado a lado (`reconstruccion.rs`,
`docx_salida.rs`)**: nuevo `ElementoFila` (imagen o forma en
una fila) y `fusionar_forma_en_banda`: un rectángulo con
relleno en línea se fusiona con la banda de imágenes
adyacente — misma banda (|Δy| ≤ 12 pt), misma altura (±24
pt), hueco ≤ 24 pt y juntas caben en el ancho útil — y salen
en un solo párrafo en orden de x, con la alineación
recalculada sobre el rango combinado. Solo rectángulos con
relleno, sin anclar (en diapositivas la posición absoluta
manda y no se toca). La causa medida del hueco: el panel está
en x −2..278 y la foto en x 298..578 — **20 pt de hueco
real** entre las mitades, por eso el primer umbral (12 pt)
no fusionaba. Verificado: la portada sale en **1 párrafo
(p0: 1 forma + 1 imagen)** y queda en la **LO p. 1** con el
texto de la presentación debajo; el libro baja de **444 a
430 páginas en LO**. Sintético portada-lado-a-lado: panel +
foto **2 = 2**, un solo párrafo. Límite: el hueco de 20 pt se
cierra en Word (los dibujos en línea van pegados).

**Tablas que eran texto (`reconstruccion.rs`)**: primero se
midió por qué 102 regiones del libro no convertían a
párrafos, con contadores nuevos por motivo
(`RECHAZOS_COLUMNAS` + línea en el reporte): **ratio bajo 0
y pocos pares 0** — el flujo no era el problema; eran las
puertas estructurales (pocas líneas 48, sin 2 columnas
principales 41, más de 3 racimos 11). Con ese dato, el
veredicto se relaja: basta **una columna con flujo** (≥40%
de soporte; las leyendas salen como párrafos propios sin
condicionar el veredicto), no hay límite de racimos, el ratio
global se mide solo sobre las columnas con flujo, y las
regiones cortas bajan a 6 líneas con 4 pares (6 líneas a dos
columnas dan 4 pares como mucho). `fusionar_para_columnas`
funde racimos débiles solo para este veredicto (sin tocar la
geometría de la tabla) para no desordenar las líneas
sangradas. Verificado: las regiones de texto en columnas
pasan de 136 a **200** y las tablas de 95 a **34** (94
filas), con las mismas palabras (**57.653 frente a 57.772,
99,67%**); quedan 6 con bordes y 11 con sombra, y las
reales siguen siendo tablas (la de las 10 lunas, 1×10,
intacta; las 6 con bordes que salieron eran figura/leyenda,
no datos). Sintéticos: dos-columnas-corta **69 = 69**,
dos-columnas-leyenda **114 = 114**.

**Guarda de diseño intentada y retirada**: antes de relajar
las puertas se intentó una guarda (región con bordes
dibujados o fondo lateral nunca es texto en columnas). La
medición la tumbó dos veces: las reglas verticales a toda la
altura del libro son los bordes de las fotos y de las bandas
de diseño, no bordes de tabla (118 de 139 bloqueos), y un
relleno lateral solapa el rectángulo de cualquier región de
texto de la página (89 bloqueos) — la guarda dejaba el libro
en 142 tablas y 86 regiones, peor que la v0.21. Se quitó y
quedó anotado en el código (`region_a_tabla`) para no
reintroducirla; el test de flujo protege solo a las tablas
reales.

**Corpus**: KillerPDF **92 limpio / 108 avisos / 110 falla**
(v0.21: 92/108/110) — **0 cambios de clase por archivo**.
py-pdf **17/23/1** (v0.21: 17/23/1) — **0 cambios de clase**.
0 pánicos/cuelgues. 0 .docx inválidos. Tiempo: 10,2 s de
conversión en KillerPDF (11,1 s en v0.21) y 6,0 s en py-pdf
(5,6 s en v0.21).

**Regresiones**: calificaciones **128/128 celdas idénticas**
al Word original verdadero, 5/5 subrayados, Arial,
verificación 252 = 252; simposio 4 tablas [4,9,16,5],
verificación 603 = 603, 1 H1 / 2 H2 / 1 H3, idioma es-MX;
evolución 66 títulos Heading 1, 2 formas nativas, 2 dibujos
rasterizados, sin TOC, enlace YouTube intacto, 14 media, 27
numPr; 004 LaTeX **2.603 = 2.603**; DOCX→PDF **7 páginas**.
Similitud por documento (método `<w:t>` vs pdftotext
-layout, igual que v0.20): simposio 98,86% (PDF 612, Word
607), evolución 95,13% (PDF 698, Word 678), calificaciones
98,41% (PDF 252, Word 256; 128/128 celdas es la medida
autorizada), Cosmos 99,67% (PDF 57.772, Word 57.653).
Render LO: simposio 5 pp, evolución 25 pp (27 en v0.21),
calificaciones 1 p; Cosmos 430 pp (444 en v0.21).

**Generador sintético**: `prueba/generar_prueba_v022.py` (3
PDFs: portada-lado-a-lado 2 = 2 con 1 forma + 1 imagen en un
párrafo, dos-columnas-corta 69 = 69, dos-columnas-leyenda
114 = 114; todos verifican exactos).

**Versión del reporte**: el encabezado del CLI dice v0.22. El
binario release queda en **8.969.432 B**: +22.168 B sobre la
v0.21 (+0,25%), sin dependencias nuevas; stripped 7.312.400 B
(lo que iría en la app). Código: 28.422 líneas. Límites que
quedan: el hueco de 20 pt de la portada se cierra en Word;
quedan 34 tablas en el libro (reales + figura/leyenda);
tablas en páginas giradas se degradan a párrafos; WMode +
`/Rotate` combinados puede ordenarse mal; AES-256 (límite
duro); archivo truncado en mitad del stream (sin `endstream`)
no reparable; Word real sin verificar.

## Alcance de la v0.21 (PDF a Word: el libro se lee — texto blanco sin fondo, portada en la página 1 y bandas azules verificadas)

**Problema**: la v0.20 dejó 4 límites honestos medidos en el
mismo libro, "Un viaje al Cosmos": (1) **496 párrafos con
texto blanco sin fondo** (529 en v0.19): portada, título,
ISBN, autores y las etiquetas de las lunas quedaban
invisibles sobre blanco; (2) **portada rota en LibreOffice**
(pp. 1–2 en blanco, preexistente desde v0.19): el render
empezaba con 2 páginas en blanco y la portada aparecía
después; (3) **tablas figura/leyenda como bandas azules
anchas en LO** (p. ej. LO p28); (4) **566 páginas en LO
frente a 230 del original**, sin desglose medido.

**Texto claro sin fondo (`reconstruccion.rs`)**: la causa
medida: `fondo_valido_para_texto` solo se aplicaba al
sombreado de celda; el sombreado de párrafo
(`parrafo_de_lineas`) solo salía de los degradados
(`sombreado_de_area`) y nunca de los rectángulos sólidos
(`rellenos`). Contado por corrida (cada `<w:r>` una vez,
con su fondo efectivo de párrafo/celda/caja de texto): la
v0.20 tenía **1.119 corridas blancas, 897 sin fondo** (247
párrafos de portada/título sobre imágenes, 61 en celdas sin
sombreado — etiquetas de figuras sobre fotos —, el resto en
párrafos de cuerpo). Ahora `parrafo_de_lineas` recibe los
`rellenos` de la página (7 sitios en `reconstruir_pagina`,
`&[]` en `reconstruir_rotados` y `construir_cuadro`, donde no
hay rellenos de página) y el sombreado se decide como en la
celda (mejor solape, ≥50% de cobertura, contraste WCAG ≥
4,5); el degradado sigue como respaldo sin puerta (decisión
de diseño de la v0.20). Y si no hay fondo que recuperar, el
texto claro se oscurece a negro: `oscurecer_texto_claro_sin_
fondo` (luminancia WCAG > 0,8 → color None) corre en un
doble post-pase — por página al final de
`reconstruir_pagina` y a nivel de documento en
`reconstruir()` antes de `doc.bloques.extend` — porque el
texto girado, las notas sin referencia y las cajas de texto
se añaden después de la página y se saltaban el primer pase
(el primer pase solo movió el conteo 149 → 144; el segundo
lo llevó a 0). El pase recorre párrafos, celdas (encabezado,
filas y título — el título se añadió tras medir que se
perdía) y cajas de texto; es idempotente (lo ya oscurecido
no vuelve a contarse). El reporte cuenta
`texto_claro_oscurecido` (suma de los dos pases). Verificado:
corridas blancas sin fondo **897 → 0** (781 con sombreado
nuevo, 116 oscurecidas; 85 párrafos/celdas en el reporte) y
las palabras no se mueven (**57.653 frente a 57.772,
99,67%**). Sintético texto-claro: título blanco sobre banda
azul → sombreado 0048E0 y sigue blanco; blanco sin fondo →
negro; negro junto a un rect azul lateral → sin sombreado;
leyenda blanca sobre rect azul pequeño → sombreado (**12 =
12**, reporte "Texto claro…: 1").

**Portada rota en LibreOffice (`raster.rs`,
`reconstruccion.rs`)**: la causa medida: el .docx empieza
con 7 párrafos de imagen/forma antes del primer texto. Los
4 primeros son PNG `wp:inline` rasterizados (media/image26–
29.png, RGBA 1154×567, ~14 KB) **casi vacíos: 0,014–0,019%
de píxeles no transparentes** — solo las marcas de corte de
imprenta ("+" en los bordes) — pero cada uno mide 577×284
pt, así que 4 × 284 pt ≈ 3 páginas de contenido invisible
empujaban la portada real a la LO p. 4. Ahora
`rasterizar_dibujo` devuelve `Result<Option<Vec<u8>>>` y
descarta el dibujo si su fracción de tinta (alfa > 0) es
< 0,1% (`MIN_TINTA = 0.001`): el umbral queda entre las
marcas (0,02%) y el dibujo real más tenue (regla fina a todo
lo ancho ~0,35%, diagonal ~0,4%, llave de evolución ~8%).
Además, en `bloque_dibujo` un `Rectangulo` blanco
(255,255,255), sin trazo, fuera de diapositivas y sin fondos
de página (`doc.fondos.is_empty()`) se descarta — es
invisible de verdad. Bug preexistente encontrado por los
contadores nuevos: `dibujos_usados.insert(idx_dib)` solo
corría cuando `bloque_dibujo` devolvía `Some`, así que un
dibujo descartado se reintentaba en el siguiente grupo y en
el pase final y se contaba varias veces; ahora se marca
usado tras cualquier intento dentro de su grupo. El reporte
cuenta `dibujos_vacios_descartados` y
`formas_blancas_descartadas`. Verificado: el libro pierde
**4 PNG de marcas de corte y 322 rectángulos blancos**
(formas 919 → 597; los azules 229, CCCCCC 212, negros 153 y
C6CFCF 2 intactos; media 336 → 332) y la portada empieza en
la **LO p. 1 con 47 palabras** (título ya negro y visible);
el libro baja de **566 a 444 páginas en LO** (vacías 168 →
82; 1–3 palabras 41 → 37; con texto 357 → 326). Sintético
marcas-corte: 4 cruces en un trazado de 544×284 pt
(tinta ~0,04%) → descartado, reporte "Dibujos casi vacíos
descartados: 1"; regla fina real → forma nativa; diagonal V
→ 1 PNG (**2 = 2**, 1 imagen). Sintético rect-blanco:
rect blanco 280×281 → descartado, reporte "Rectángulos
blancos…: 1"; gris C6CFCF → forma nativa (**2 = 2**). Dos
lecciones del diseño de los sintéticos, medidas de primera
mano: (1) una caja de marcas que cubre ≥80% de ancho Y alto
la consume antes `filtrar_dibujos_consumidos` como fondo de
página completa — la caja de prueba debe quedar por debajo
del 80% de alto (544×284 funciona); (2) dos rectángulos con
bordes colineales compartidos se comen entre sí por la regla
de borde compartido de `dibujo_consumido` (preexistente,
para fondos de celda) — la prueba usa rectángulos no
adyacentes. Límite que queda: las dos mitades de la portada
(panel gris y foto) se apilan en vertical en vez de ir lado
a lado; reconstruirlas lado a lado exigiría una tabla o
columnas, fuera de esta ronda; la portada ocupa las LO pp.
1–2.

**Bandas azules de figura/leyenda (verificadas, sin
cambio)**: render del original: p. 10 trae una banda azul
de capítulo a todo lo ancho (~30% de la página) con
"Agradecimientos" en blanco; p. 15 trae una columna lateral
azul de toda la altura detrás de la foto de la Figura 1.1 y
su leyenda blanca. En LO, la p28 es la continuación vMerge
de esa columna real partida entre páginas (la tabla 275 es
de 27 filas: texto a 2 columnas + columna izquierda con la
leyenda de la Figura 1.1 en una celda fusionada verticalmente
de 16 filas; el texto de la leyenda, 451 caracteres, ocupa
~100 pt arriba y el resto de la celda (~350 pt) queda azul
vacío — correcto, es el lateral del original). Las 74 celdas
azules del .docx llevan texto real (la más corta, "HOY", 3
caracteres); 0 imágenes dentro de tablas; 0 párrafos con
sombreado de párrafo. Quitar el sombreado perdería el diseño
original: no se toca nada, y la v0.21 lo deja anotado. La
leyenda se lee en blanco sobre azul (LO p19: "Figura 1.1.
Nuestro pequeño Sistema Solar…", 380 palabras).

**Páginas en LibreOffice (desglose medido)**: 444 = 230
(original) + 72 (los 229 saltos explícitos del PDF — fieles,
se conservan; sin ellos el libro queda en **367 páginas**,
medido quitando los 229 saltos de una copia) + ~85 (texto a
una columna + Frutiger→Noto Sans: altura de texto ~1,37×;
el original trae 9.904 líneas / 55.670 palabras, 5,62
palabras/línea a 2 columnas; el render LO sin saltos trae
6.274 líneas / 55.281 palabras, 8,81 palabras/línea a 1
columna — menos líneas que el original, así que la inflación
viene de la estructura vertical, no de líneas más anchas) +
~180 (imágenes/tablas/espaciado con derrame, incluidas 82
páginas vacías). La sustitución de fuente sola no se puede
aislar con precisión desde esta VM; no es arreglable en el
motor y queda anotada.

**Corpus**: KillerPDF **92 limpio / 108 avisos / 110 falla**
(v0.20: 92/108/110) — **0 cambios de clase por archivo**.
py-pdf **17/23/1** (v0.20: 17/23/1) — **0 cambios de clase**.
0 pánicos/cuelgues. 0 .docx inválidos. Tiempo: 11,1 s de
conversión en KillerPDF (7,9 s en v0.20) y 5,6 s en py-pdf
(4,5 s en v0.20): la subida (+3,2 s / +1,1 s) es el escaneo
de rellenos por párrafo del sombreado nuevo y el doble
post-pase, concentrada en los archivos más densos (2404
+0,50 s, 2501.02868v1 +0,46 s, GeoTopo +0,57 s). Es el
precio de la precisión, y el usuario prefiere precisión
antes que velocidad.

**Regresiones**: calificaciones **128/128 celdas idénticas**
al Word original verdadero, 5/5 subrayados, Arial,
verificación 252 = 252; simposio 4 tablas [4,9,16,5],
verificación 603 = 603, 1 H1 / 2 H2 / 1 H3, idioma es-MX;
evolución 66 títulos Heading 1, 2 formas nativas, 2 dibujos
rasterizados, sin TOC, enlace YouTube intacto, 14 media, 27
numPr; 004 LaTeX **2.603 = 2.603**; DOCX→PDF **7 páginas**.
Similitud por documento (método `<w:t>` vs pdftotext
-layout, igual que v0.20): simposio 98,86% (PDF 612, Word
607; faltan 7 — los 6 pies quitados a propósito y "Sala:"
partida), evolución 95,13% (PDF 698, Word 678; faltan 34 —
numeritos sueltos y palabras con ":" partidas), calificaciones
98,41% (PDF 252, Word 256; 128/128 celdas es la medida
autorizada), Cosmos 99,67% (PDF 57.772, Word 57.653; faltan
192 y de más 73, todos artefactos de tokenización). Render
LO: simposio 5 pp, evolución 27 pp, calificaciones 1 p
(iguales a v0.20); Cosmos 444 pp (566 en v0.20).

**Generador sintético**: `prueba/generar_prueba_v021.py` (3
PDFs: texto-claro 12 = 12, marcas-corte 2 = 2 con 1 imagen,
rect-blanco 2 = 2; todos verifican exactos).

**Versión del reporte**: el encabezado del CLI dice v0.21. El
binario release queda en **8.947.264 B**: +6.896 B sobre la
v0.20 (+0,1%), sin dependencias nuevas; stripped 7.298.704 B
(lo que iría en la app). Código: 28.125 líneas. Límites que
quedan: las mitades de la portada se apilan en vertical;
quedan 95 tablas en el libro (reales + figura/leyenda);
tablas en páginas giradas se degradan a párrafos; WMode +
`/Rotate` combinados puede ordenarse mal; AES-256 (límite
duro); archivo truncado en mitad del stream (sin `endstream`)
no reparable; Word real sin verificar.

## Alcance de la v0.18 (PDF a Word: los restos del Paquete D — imágenes inline, decodificadores, aviso de JavaScript, pgNumType, numeritos de lista, portada, orden en giradas, /Length indirecto)

**Problema**: del análisis completo (127 cosas) quedaban 8
restos del Paquete D y de rondas anteriores: el lector no
entendía las imágenes inline BI/ID/EI (008 perdía su imagen y
su texto sin aviso), faltaban los decodificadores LZW,
ASCIIHex y RunLength (007 solo daba 3 de 6 imágenes) y Brotli,
el PDF con JavaScript no se avisaba, las etiquetas /PageLabels
solo se leían y reportaban (pgNumType pendiente), los numeritos
sueltos de las listas de evolución eran las únicas palabras que
faltaban (698 vs 678), la portada de evolución salía con el
orden cambiado y sin alinear, el orden de lectura en páginas
giradas sin etiquetar seguía aproximado (la v0.17 declaraba
correcto un orden que era falso), y un /Length indirecto a un
objeto inexistente no se reparaba.

**Imágenes inline BI/ID/EI (`pdf_entrada.rs`)**: el
`Tokenizador` gana `posicion()`/`establecer_posicion()`/
`datos()`/`saltar_un_blanco()`; `diccionario_inline()` expande
las claves (W/H/BPC/CS/D/DP/F/IM) y `token_a_objeto()`/
`expandir_abreviatura()` los valores (filtros A85/AHx/Fl/LZW/
RL/DCT/CCF/JPX/JBIG2; espacios G/RGB/CMYK/I);
`ejecutar_imagen_inline()` intercepta `BI`, lee el dict hasta
`ID`, localiza los datos en crudo y coloca con la CTM;
`localizar_fin_inline()` usa la longitud exacta de muestras
cuando no hay filtro y si no escanea buscando blanco+EI
validando cada candidato por decodificación (máximo 20; si
ninguno valida, el primer EI sin validar); cada inline recibe
un id sintético único `(u32::MAX - n, 0)`. Hallazgo: el content
stream de 008 usa `/Filter [/ASCII85Decode /FlateDecode]` y
`get_page_content()` de lopdf devuelve los bytes crudos cuando
no puede descomprimir (lopdf solo maneja Flate/LZW) — el motor
tokenizaba basura y perdía TODO el texto y la imagen. Solución:
`descomprimir_stream()` (lopdf primero, luego `pelar_filtros`,
luego crudo) y `contenido_pagina()` propia, aplicadas también a
`ejecutar_forma` y a los otros 8 sitios de
`decompressed_content()`. Verificado: 008 pasa de 0 a **1
media** (PNG 16×16, píxeles idénticos a la referencia, md5
`5256d18982ea`) y el texto "Test" se recupera (1 = 1).

**Decodificadores que faltaban (`pdf_entrada.rs`)**:
`decodificar_ascii_hex` (blancos ignorados, `>` termina,
dígito impar con 0), `decodificar_run_length` (PackBits, tope
512 MB), `decodificar_lzw` (códigos 9–12 bits MSB primero,
ClearTable 256, EOD 257, EarlyChange 1 — el ancho crece cuando
el siguiente código libre es 2^ancho − 1; tabla como
`Vec<(u32, u8)>` con `reconstruir_lzw` aparte; tope 512 MB) y
`decodificar_brotli` por FFI con dlopen de
`libbrotlidec.so.1`/`.so` (API streaming; si falta la librería,
error → imagen fallida con aviso, no pánico; tope 512 MB).
`libbrotlidec.so` sí está instalada en la VM; crates.io
devuelve 403 por el proxy; `libc` ya está en `Cargo.lock` como
transitiva. `pelar_filtros()` pela la cadena en el orden
listado; los filtros de formato (DCT, JPX, CCITT, JBIG2) no se
pelan. `decodificar_imagen()` refactorizada: el terminal es el
último filtro de formato de la cadena (se pelan los previos);
sin terminal se pelan todos y se aplica `muestras_a_rgb`
generalizada (el índice del filtro de muestras es el último de
Flate/LZW/Brotli). Verificado con píxeles exactos:
007-imagemagick-images (6 imágenes 16×16) pasa de 3 a **6
media**; imagemagick-lzw.pdf de 0 a **1 media**;
033-brotli-predictors de 1 a **2 media** (Flate y Brotli, ambas
con Predictor 15, píxeles idénticos, md5 `2540c8b20340`).

**Aviso de JavaScript (`pdf_entrada.rs`, `pdf_a_word.rs`)**:
`detectar_javascript()` revisa el catálogo (`/Names
/JavaScript`, `/OpenAction` con `/S /JavaScript`) y escanea
recursivamente TODOS los objetos (`contiene_javascript()`,
necesario porque en javascriptaction.pdf la acción está anidada
en `/A << /S /JavaScript... >>` dentro de la anotación).
`PdfLeido.tiene_javascript` y `ReporteConversion.
tiene_javascript`; el aviso va al vector `reporte.avisos`
(para que la app y los corredores lo recojan igual que el
resto): "El PDF trae JavaScript: no se convirtió (Word no lo
ejecuta en un documento convertido) y no se ejecutó durante la
conversión". Verificado: 034-javascript-clock y
javascriptaction.pdf avisan; control negativo (simposio, sin
JS) sin aviso. En el corpus el aviso queda en 10 archivos
KillerPDF y en 034.

**pgNumType desde /PageLabels (`pdf_entrada.rs`,
`docx_salida.rs`)**: `RangoEtiqueta { pagina, etiqueta,
estilo, inicio, prefijo }`; `leer_etiquetas_pagina()` devuelve
el vector de rangos; `DocumentoSalida` gana `etiquetas_pagina`
y `secciones_pagina` (primera página 1-based de cada sección);
`xml_pg_num_type()` busca el último rango con inicio ≤ página
(D/""→decimal, R→upperRoman, r→lowerRoman, A→upperLetter,
a→lowerLetter; start = St + (página − inicio)) y se emite tras
`pgMar` en los tres `sectPr` (portada, cambio de sección y
final). Los prefijos (/P) no tienen equivalente en Word y se
anotan en el reporte. Verificado con sintético etiquetas.pdf
(4 pp, /PageLabels [0: /S /r /St 1; 2: /S /D /St 1 /P (Cap.)],
pp. 1–2 verticales y 3–4 horizontales): `pgNumType lowerRoman
start=1` en la sección 0 y `decimal start=1` en la sección 1;
LibreOffice abre el .docx y renderiza 4 pp. Ningún archivo del
corpus trae /PageLabels.

**Numeritos sueltos de lista (`reconstruccion.rs`,
`docx_salida.rs`)**: causa confirmada — `EstadoListas` se crea
una vez en `reconstruir()` y se comparte entre páginas; cada
lista nueva recibe un numId nuevo, pero como todos comparten
abstractNum 1 y `xml_numbering()` no escribía `startOverride`,
Word continuaba la numeración del numId anterior. El PDF
original SÍ reinicia en 1 en cada diapositiva (verificado con
pdftotext -layout: diapositivas 3, 18, 19 y 21 empiezan en 1.).
`Lista` gana `inicio: Option<u32>` (fijado a `marcador.valor`
cuando la lista numerada es nueva); `Ctx.num_ids` pasa a
`Vec<(u32, Option<u32>)>`; `xml_numbering()` escribe
`<w:lvlOverride w:ilvl="0"><w:startOverride w:val="N"/>
</w:lvlOverride>` para cada numId numerado con inicio (numId 1,
viñetas, queda sin override). Verificado: evolución.docx tiene
numIds 2–5 con `startOverride w:val="1"`; render LibreOffice
(26 pp): diapositiva 18 ("La selección natural…", p. LO 20) 1.,
2., 3., 4.; diapositiva 19 (p. LO 21) 1., 2., 3.; diapositiva
21 (p. LO 23) 1., 2., 3., 4., 5. (antes 5–8, 9–11, 12–14). La
comparación palabra por palabra contaba los numeritos como
"faltantes" por artefacto del método (las etiquetas de
numeración no son nodos `<w:t>`); 0 marcadores genuinamente
perdidos (27 marcadores = 27 numPr). Sintético
listas-reinicio.pdf (2 páginas, listas 1-2-3 y 1-2): numIds 2 y
3 con `startOverride w:val="1"`.

**Orden y alineación de la portada de evolución
(`pdf_entrada.rs`, `reconstruccion.rs`, `docx_salida.rs`)**:
medido con el mismo método en ambos (render a 72 dpi, filas no
blancas): ORIGINAL p1 título 119..157, imagen 226..442, autor
495..515; CONVERTIDO v0.18 p1 título 102..144, imagen 167..384,
autor 412..433. **Subrayado del autor**: es un polígono
cerrado `m/l/h/f*` (8 segmentos, 141,24 × 1,56 pt, 2,67 pt bajo
la base), NO un `re`, así que quedaba como segmentos
`Trazo::Linea` y el relleno no registraba `LineaFina`.
`registrar_rectangulos_finos_como_lineas()` (en
`pintar_trazado()`, cuando `relleno_visible && !trazo_visible`):
recoge segmentos horizontales ≥ 8 pt, fusiona tramos
colineales contiguos (misma y ±0,5, hueco ≤ 1 pt —
imprescindible porque cada tramo cubre solo 1/3 del fragmento),
busca un borde paralelo a 0,3–2,0 pt con solape ≥ 80% y
registra solo el borde superior con grosor = distancia entre
bordes y color de relleno; tope de 500 segmentos. Verificado:
el autor tiene `<w:u w:val="single"/>` y es el **único**
subrayado de todo el documento (0 falsos positivos en las
otras 22 diapositivas); calificaciones intacta, 5/5
subrayados. **Centrado de imagen**: `alineacion_imagen(x0, x1,
ancho_pagina)` (centro si |centro − ancho/2| ≤ 8 pt, misma
tolerancia que el centrado de párrafos); campo `alineacion` en
`Bloque::Imagen` y `Bloque::FilaImagenes`; `xml_jc_imagen()`
emite `<w:jc w:val="center"/>` / `"right"` en el pPr.
Verificado: la imagen de la portada renderiza en x 126..839
(original 120..837). **Alineación derecha del autor**: el
autor es una nota al pie sin referencia, así que no pasa por
`parrafo_de_lineas` sino por `notas_sin_referencia`;
`procesar_pie` devuelve ahora la geometría (x0, x1, y_base);
`sangria_derecha()` comprueba que no está centrado, es más
estrecho que la mitad de la página y su borde derecho está a
≤ 4 pt del de una imagen de contenido que termina por encima
de su base; `xml_parrafo` emite `jc=right` + `<w:ind
w:right="N"/>`. Verificado: el autor tiene `jc=right` +
`w:ind w:right="1595"` (79,75 pt) y renderiza en x 677..839
(original 696..837; borde derecho exacto a 2 pt). Solo 1
`jc=right` en todo evolución; 0 en simposio y calificaciones.
**Límite que queda**: los huecos verticales — el título lleva
`w:before=831` pero los párrafos de imagen y autor no llevan
espaciado "antes" medido; la portada convertida está
comprimida ~83 pt en vertical (102..433 frente a 119..515).
Diseño anotado para v0.19: conservar los huecos medidos como
antes/después alrededor de bloques de imagen (fórmula tipo
`antes_tras_tabla`; cuestión abierta: el tope de 30 pt de
`redondear_espaciado` recortaría huecos reales de 50+ pt).

**Orden de lectura en páginas giradas sin etiquetar
(`pdf_entrada.rs`, `reconstruccion.rs`, `verificacion.rs`)**:
`girar_pagina_a_visual()` (al final de `leer_pagina`,
después de la asociación fragmento↔enlace y antes de calcular
`texto_rotado`) transforma TODA la geometría a espacio de
visualización (fragmentos con ángulo compuesto, imágenes,
reglas, rellenos, degradados, líneas finas descartadas en
90/270, dibujos, anotaciones). `medir_margenes()` unificado (se
eliminó la rama girada); `alto_efectivo()`/`ancho_efectivo()`
usados en `reconstruir()`, `dividir_columnas`,
`agrupar_lineas`, `es_portada`, `clasificar_imagen` y
anotaciones; `reconstruir_rotados()`: una `Linea` por grupo
(fusión por hueco > 1,6× tamaño), rama boca abajo (Tm 180°),
`hueco_entre()` ahora `pub(crate)` y consciente de la
dirección (el hueco en y solo vale dentro de la misma columna,
|Δx| ≤ 4 pt — esto arregló el bug "leftx" en 027);
`palabras_pdf()` en `verificacion.rs` consciente de la
rotación. Verificado: sintético girado orden **Segunda,
Primera, Tercera** (3 = 3, correcto; la v0.17 lo declaraba
correcto y era falso). habibi-rotated: **10 palabras PDF = 10
Word** (v0.17: 8 = 8; diferencia por un espacio entre corridas
TJ adyacentes en pp. 180/270). 027: **80 palabras en el Word
(igual que v0.17)**, 23 párrafos (v0.17: 16). En
2501.02747v1 se recupera una tabla matemática real de 4×13
(712 palabras, antes párrafos revueltos) y las palabras
pegadas se separan ("bytwo" → "by two"); 47 tablas frente a
42. Límites: tablas en páginas giradas se degradan a párrafos
(sin caso en el corpus); texto WMode + /Rotate combinados
puede ordenarse mal; texto Tm girado dentro de página girada
con dirección RTL horizontal es caso límite; la fusión de
columnas exige |Δx| ≤ 10 pt; el motor no aplica CropBox
(preexistente).

**/Length indirecto a objeto inexistente (`pdf_entrada.rs`)**:
`valor_length()` parsea /Length directo o indirecto;
`reparar_longitudes()` ya parcheaba el indirecto inexistente,
salvo que `dict_y_stream()` o `longitud_real_stream()`
fallaran antes. El caso que fallaba: **falta el `endobj` tras
`endstream`** — `longitud_real_stream` exigía `endobj` detrás.
`tras_endstream_relajado()` (acepta fin de archivo,
`xref`/`trailer`/`startxref`/`%%EOF`, o inicio de otro objeto
`N G obj`); `longitud_real_stream` devuelve
`Option<(usize, usize, bool)>` = (longitud, fin de "endstream",
¿le sigue "endobj"?): primera pasada estricta (endobj), si
ninguna casa, primera pasada relajada; `reparar_longitudes`
inserta el `endobj` que falta (`\nendobj` justo tras
"endstream") cuando `tiene_endobj` es false, independiente del
parche de /Length (los parches se aplican de atrás hacia
delante). Verificado con 4 sintéticos ad-hoc (luego pasados al
generador v018): A) /Length 99 0 R inexistente, stream plano →
3 = 3; B) /Length 99 0 R + FlateDecode → 3 = 3; C) /Length 7 0
R a objeto que es un dict → 3 = 3; D) /Length 99 0 R + sin
`endobj` tras `endstream` → **3 = 3 tras el arreglo** (antes 0
palabras). Caso trampa: stream con la palabra "endstream"
dentro de una cadena literal + /Length indirecto inexistente →
4 = 4, texto completo, sin confusión. Límite: archivo
truncado en mitad del stream (sin `endstream` siquiera) no es
reparable de forma segura.

**Corpus**: KillerPDF **92 limpio / 108 avisos / 110 falla**
(v0.17: 97/103/110). Los únicos 5 cambios de clase son
LIMPIO→AVISOS por la detección de JavaScript
(PagePosition_any_rest, TextField1_empty, TimeField,
form_combobox_time, run_custom_validate_script) — la función
nueva funcionando, no una regresión. 0 fallos nuevos, 0
pánicos/cuelgues. Tiempo: 7,5 s de conversión (35,5 s de pared
con validación python-docx de 310 archivos). py-pdf **17/23/1**
(v0.17: 18/22/1). El único cambio es 013-reportlab-overlay
LIMPIO→AVISOS: su content stream usa `/Filter [/ASCII85Decode
/FlateDecode]` (como 008) y la v0.17 lo perdía todo — docx
vacío clasificado LIMPIO por error; la v0.18 recupera las 3
líneas ("Signed: 12-34-2007T12:34:56", "Fingerprint:
asdfSa2123", "Name: Foo Bar"). Es una mejora, no una
regresión. Tiempo: 4,3 s de conversión (9,0 s de pared). Una
pasada intermedia dio 97/103/110 en KillerPDF porque el aviso
JS aún no estaba en la lista de avisos parseada por los
corredores y porque el corredor reanudable reutilizó
resultados del binario anterior; la pasada limpia final (jsonl
y salidas borrados) es la válida: 92/108/110.

**Regresiones**: calificaciones **128/128 celdas idénticas** al
Word original verdadero, 5/5 subrayados, Arial, verificación
252 = 252; simposio 4 tablas [4,9,16,5], verificación 603 =
603, 1 H1 / 2 H2 / 1 H3, idioma es-MX; evolución 66 títulos
Heading 1, 2 formas nativas, 2 dibujos rasterizados, sin TOC,
enlace YouTube intacto, 14 media, 27 numPr, 8 `wp:anchor` + 22
`wp:inline`; 004 LaTeX **2.603 = 2.603**; DOCX→PDF **7
páginas**. Comparación palabra por palabra (solo nodos
`<w:t>` vs pdftotext -layout): simposio PDF 612 vs docx 607 —
faltan solo las 6 palabras de pie "Página 12/13/14" quitadas a
propósito y "Sala:" partida en dos corridas; 0 inventadas.
Evolución PDF 698 vs docx 678 — faltan solo las palabras con
":" partidas en dos corridas (los numeritos ya no faltan: van
en numPr con startOverride); 0 inventadas. GeoTopo: PDF
30.256, Word 31.956 (+1.700; idéntico a v0.17), 263 tablas,
4.559 imágenes, 2,1 s. 2501.02747v1: 10.095 en el PDF, 10.522
en el Word (+427; v0.17: +404), 47 tablas (v0.17: 42) — la
tabla matemática real de 4×13 recuperada por el orden en
giradas. Render LO: simposio 5 pp, evolución 26 pp,
calificaciones 1 p (iguales a v0.17).

**Generador sintético**: `prueba/generar_prueba_v018.py` (10
PDFs: inline-imagen, decodificadores-lzw,
decodificadores-asciihex, decodificadores-runlength,
decodificadores-brotli, javascript, etiquetas,
listas-reinicio, portada, length-indirecto; todos verifican
exactos). Dos bugs del generador, encontrados y corregidos: (1)
el codificador LZW subía el ancho un código antes que el
decodificador (el decodificador añade la entrada al leer el
código siguiente al que la creó) → "LZW: código inválido 711";
corregido con `subir_pendiente` (la subida se aplica tras
emitir el código siguiente), verificado por round-trip en
Python antes de tocar el generador; (2) `png_filtrar`
reiniciaba `prev` a ceros por fila (filtros Up/Average/Paeth
malos desde la fila 2); corregido a una sola pasada con la
lista de filtros. También se corrigieron los ids de objeto en
`pdf_etiquetas` y `pdf_listas` (las páginas no eran 3–6; ahora
se parchea Kids con los ids devueltos). **Píxeles idénticos en
los 5 decodificadores** (md5 `25f01711aacf769dd3a81103a2de0834`
para la imagen 16×16 en LZW, ASCIIHex, RunLength, Brotli
plano, Brotli+predictor e inline).

**Versión del reporte**: el encabezado del CLI dice v0.18. El
binario release queda en **8.903.320 B**: +106.816 B sobre la
v0.17 (+1,2%), sin dependencias nuevas (Brotli por dlopen, no
por crate); stripped 7.262.736 B (lo que iría en la app).
Código: 27.182 líneas, ~1,1 MB. Límites que quedan: huecos
verticales de la portada de evolución (conservar los huecos
medidos como antes/después alrededor de bloques de imagen);
tablas en páginas giradas se degradan a párrafos; WMode +
/Rotate combinados puede ordenarse mal; AES-256 (límite duro);
archivo truncado en mitad del stream (sin `endstream`) no
reparable; contraseñas de los 4 cifrados del corpus
desconocidas.

## Alcance de la v0.17 (PDF a Word: Paquete D — texto vertical y bidireccional, Type3, Lab/Separation/DeviceN, degradados y patrones, transparencia, XMP; más los restos de rondas anteriores)

**Problema**: el análisis completo del PDF (127 cosas) dejaba
para el final lo exótico: el árabe 015 salía ilegible (6 glifos
� por un parser ToUnicode por líneas que descartaba los pares
con destino vacío), el Type3 daba todo � (su tabla de nombres de
glifo no aceptaba nombres de un carácter), los colores Lab,
Separation y DeviceN podían salir negros o perderse, los
degradados Gouraud/Coons y los patrones de mosaico se perdían en
silencio, el operador `gs` no se entendía (la transparencia ni se
leía), los metadatos XMP no llegaban a las propiedades del .docx,
y quedaban restos: los márgenes se medían mal en páginas giradas
sin etiquetar, los roles Table/Caption promocionaban a título un
párrafo grande, el /Lang era solo a nivel de documento, el
marcador "[Página sin texto convertible en esta versión]" inventaba
7 palabras en cada página vacía, y un /Length corto con carga
estricta exitosa dejaba la página vacía sin disparar la reparación
(el caso T03_007_offset_wrong.pdf: en v0.16 daba un Word vacío
clasificado LIMPIO).

**Texto vertical y bidireccional (`pdf_entrada.rs`,
`reconstruccion.rs`)**: `parsear_to_unicode` reescrito por tokens
(grupos `<hex>` y corchetes `[]`, comentarios `%...` saltados;
bfchar en orden con `<>` como cadena vacía; bfrange triple o con
lista). `nombre_glifo_a_char` acepta nombres de un carácter y
`uniXXXX`/`uXXXX`. `es_rtl_fuerte`/`es_ltr_fuerte`/
`direccion_fragmento`/`reordenar_rtl_linea` invierten cada racha
máxima de ≥2 fragmentos puramente RTL. `InfoFuente` trae `wmode`
y `anchos_verticales` (de /WMode y /W2 del CIDFont); `EstadoTexto`
trae `ty`; `Fragmento` trae `vertical`; las ramas verticales de
`mostrar_texto`/`mostrar_array` avanzan los glifos hacia abajo con
el vector (v1x, v1y) y `reconstruir_rotados` agrupa las columnas
verticales de derecha a izquierda, de arriba abajo. Verificado:
habibi "حَبيبي habibi" + "حَبيبي", **0 �, 2 = 2** (antes 6 �);
habibi-rotated **8 = 8** en sus 4 páginas; sintético
vertical-wmode.pdf "Horizontal", "ABC", "DEF" en orden correcto,
3 = 3.

**Espacios de color Lab, Separation y DeviceN
(`pdf_entrada.rs`)**: `FuncionTinte` (Exponencial/Muestreada/
Cosida), `leer_funcion` (tipos 0/2/3; tipo 4 PostScript → error
claro), `evaluar_funcion` (muestreada con interpolación
multilineal), `lab_a_rgb` (Lab→XYZ con punto blanco, Bradford
D50→D65 salvo D65, XYZ→sRGB), `EspacioColorResuelto` y
`resolver_espacio_color` (Indexed/ICCBased/Lab/Separation/
DeviceN, con referencias), `espacio_muestras`/`muestras_a_rgb` con
los tres brazos nuevos; `cs`/`sc`/`scn` reescritos; los espacios
se cargan por página y se fusionan/restauran en `ejecutar_forma`.
Verificado con sintético colores.pdf: texto Separation **8080FF
exacto**, texto Lab L=50 → **777777**, imagen Separation 4×2 con
tintes 0/.25/.5/1 exactos, imagen Lab 2×2 (blanco, negro, gris
L=50, rojo L=50 a=80 exacto contra una implementación
independiente en Python), imagen DeviceN 2×2 exactos;
verificación 2 = 2, 3 imágenes.

**Degradados Gouraud/Coons y patrones de mosaico
(`pdf_entrada.rs`)**: `LectorBits` (MSB primero);
`color_dominante_gouraud` (tipos 4–7; Coons y tensor-product solo
con los colores de las esquinas; tope 20.000 vértices);
`color_dominante_tiling` (primer color `rg`/`k`/`g`/`sc`/`scn` del
contenido del mosaico); `color_dominante_shading` reescrito para
tipos 2/3 por función y 4–7 por Gouraud; contador
`sombreados_aproximados` hasta el reporte ("Degradados y patrones
aproximados con su color dominante: N"). Hallazgo: `as_dict()` de
lopdf 0.31 devuelve Err para streams — se toma el dict del stream
cuando falla. Verificado: sombras.pdf conteo 3, sombreado
**555555**; sombras-coons.pdf conteo 1, **808080**;
sombras-mosaico.pdf conteo 1, **FF0000**; 6 = 6, 3 = 3, 3 = 3.

**Transparencia y modos de fusión (`pdf_entrada.rs`)**: `ExtGState`
(ca, ca_trazo, bm, smask) cargado de /Resources; brazo `gs`
(ca/CA con clamp 0–1; BM ≠ Normal avisa; SMask avisa);
`alfa_relleno`/`alfa_trazo` en `EstadoTexto`; alfa 0 descarta el
fragmento y lo cuenta como invisible (igual que Tr 3);
`pintar_trazado` solo guarda la regla/relleno/degradado si su
trazo/relleno se ve. Verificado con sintético transparencia.pdf:
"Invisible" (ca=0) NO está en el docx, "Visible" (ca=0.5) sí,
"Mezcla" (BM Multiply) sí + aviso, "Mascara" (SMask) sí + aviso;
verificación 4 = 4.

**Metadatos XMP → propiedades (`pdf_entrada.rs`,
`docx_salida.rs`)**: `MetadatosPdf` (título, autor, asunto,
palabras clave, creador, productor, fechas); `leer_xmp` con
quick-xml (dc:title/dc:creator/dc:description/dc:subject,
xmp:CreatorTool/xmp:CreateDate/xmp:ModifyDate, pdf:Producer);
**XMP manda sobre /Info**; `xml_core(doc)` dinámico reemplaza la
const CORE estática (sin metadatos mantiene "Documento convertido
por Nwish" / creador "Nwish"). Verificado con sintético xmp.pdf:
título "Documento de prueba XMP", autor "Vicente Morales",
created 2026-12-02T10:00:00-06:00, modified
2026-12-03T02:00:00-06:00 (los de XMP, no los de /Info);
verificación 1 = 1; la línea de reporte dice título y autor.

**Restos**: (a) **márgenes en páginas giradas sin etiquetar**
(`medir_margenes`): la rama `rotacion == 0` intacta; la rama
girada convierte cada fragmento y cada regla a su caja en espacio
de visualización (rot 90: x = h − y, y = x; rot 270: x = y,
y = w − x; rot 180: x = w − x, y = h − y) — sintético
girado-sin-etiqueta.pdf: izq 1930, der 1590, arriba 1440, abajo
1440 twips (antes der 2880 e inf 0); orden "Primera Tercera" /
"Segunda" correcto, 3 = 3; habibi-rotated 8 = 8. (b) **Roles
Table/Caption**: si todos los fragmentos con rol son Tabla o
Caption, el párrafo es Normal aunque sea grande. (c) **/Lang por
fragmento**: `Fragmento.lang` → `Corrida.lang`; `xml_corrida`
escribe `<w:lang>` solo cuando difiere del idioma del documento;
sintético lang.pdf: un solo w:lang "en-US", 9 = 9. (d) **Marcador
de página vacía eliminado del cuerpo**: la página vacía solo se
cuenta en el reporte ("Páginas vacías (sin texto ni imagen): N");
separation8bitDeviceRGB.pdf ahora da **0 palabras en el Word, 1
imagen, sin marcador** (antes 7 palabras inventadas). (e)
**/Length corto con carga estricta exitosa**: tras la extracción,
si alguna página salió vacía pese a traer contenido, se intenta
`reparar_pdf` una vez y solo se acepta si recupera contenido
legible (sin recursión). Premisa verificada con un programa Rust:
lopdf carga el sintético length-corto.pdf en estricto pero
`get_page_content` devuelve 0 bytes; el motor recupera "Texto
completo recuperado" **3 = 3**. En el corpus,
T03_007_offset_wrong.pdf pasa de LIMPIO (Word vacío en silencio)
a AVISOS con "Hello PDF-world!" **2 = 2** y aviso de reparación.
(f) **AES-256: límite duro, no factible en v0.17** — lopdf 0.31 no
tiene AES en absoluto (su `encryption.rs` solo usa Rc4; sin
dependencias aes/sha2/cbc); haría falta implementar los algoritmos
de contraseña R=5/R=6 de PDF 2.0 (SHA-256/384/512 + AES-128-CBC
para el bucle de 64 rondas + AES-256-CBC) con dependencias nuevas
y un pre-descifrado antes de que lopdf cargue; el archivo AES-256
del corpus tiene contraseña desconocida, así que no habría prueba
de extremo a extremo con un archivo real de todos modos.

**Corpus**: KillerPDF **97 limpio / 103 avisos / 110 falla**
(v0.16: 98/102/110); el único cambio de clase es T03_007
(recuperación genuina, no regresión); 0 pánicos, 0 cuelgues, 0
.docx inválidos; 8,6 s (v0.16: 8,3 s). py-pdf **18/22/1, idéntico
a v0.16**, 0 cambios de clase, 0 pánicos/cuelgues/inválidos;
4,6 s. Habibi pasa a LIMPIO (0 �).

**Regresiones**: calificaciones **128/128 celdas idénticas** al
Word original, 5/5 subrayados, Arial, verificación 252 = 252;
simposio 4 tablas [4,9,16,5], verificación 603 = 603, 1 H1 / 2 H2
/ 1 H3, idioma es-MX; evolución 66 títulos Heading 1, 2 formas
nativas, 2 dibujos rasterizados, 0 BFBFBF, sin TOC, enlace
YouTube intacto, 14 media; 004 LaTeX **2.603 = 2.603**; DOCX→PDF
**7 páginas**. Comparación palabra por palabra (solo nodos
`<w:t>` vs pdftotext -layout): simposio PDF 612 vs docx 607 —
faltan solo las 6 palabras de pie "Página 12/13/14" quitadas a
propósito y "Sala:" partida en dos corridas; 0 inventadas.
Evolución PDF 698 vs docx 678 — faltan solo los números sueltos
de lista (1., 2., 3., 4., 5., 6., •) y las palabras con ":"
partidas en dos corridas; 0 inventadas. GeoTopo: PDF 30.256,
Word 31.956 (+1.700; v0.16: +1.669), mismo aviso preexistente,
263 tablas, 4.559 imágenes, 2,1 s. 2501.02747v1: 9.993 en el PDF,
10.387 en el Word (+404; v0.16: +484), 42 tablas. Render LO:
simposio 5 pp, evolución 26 pp (igual que en v0.16; las 2 fotos
de ancho completo se derraman a página propia; contenido
intacto).

**Generador sintético**: `prueba/generar_prueba_v017.py` (11 PDFs:
vertical-wmode, type3-sin-mapa, transparencia, xmp, colores,
sombras, sombras-coons, sombras-mosaico, lang,
girado-sin-etiqueta, length-corto; todos verifican exactos).

**Versión del reporte**: el encabezado del CLI dice v0.17. El
binario release queda en **8.796.504 B**: +130.280 B sobre la
v0.16 (+1,5%), sin dependencias nuevas; stripped 7.169.904 B (lo
que iría en la app). Código: 25.380 líneas, ~1,0 MB. Límites que
quedan: cifrado AES-256 (V=5/R=5-6) no soportable por lopdf 0.31
(límite duro, ver arriba); contraseñas de los 4 cifrados del
corpus desconocidas; /Length indirecto a objeto inexistente no se
repara (queda el error limpio); etiquetas /PageLabels solo se
leen y reportan (pgNumType pendiente); páginas giradas sin
etiquetar siguen aproximadas en el orden de lectura (los
márgenes ya se miden bien); 268346 se recupera parcial
(verificación 12.939 vs 12.960; pdftotext cuenta 22.514 porque
separa cada punto de los puntos suspensivos como palabra — 9.588
de la diferencia son eso —, el contenido real recuperado es
~97%).

## Alcance de la v0.16 (PDF a Word: reparación tolerante de xref/trailer, figuras de ancho completo entre columnas, palabras partidas por guión)

**Problema**: los 7 fallos REALES del corpus compartían una causa:
lopdf rechazaba archivos con la tabla de referencias (xref) o el
trailer dañados, aunque pdfinfo y pdftotext los abrían bien (los
otros 142 fallos de KillerPDF son archivos deliberadamente rotos
que DEBEN fallar). Además, en 2404 se perdían en silencio figuras
de ancho completo entre columnas (su centro cae en el canal entre
columnas, fuera de todos los grupos) y las palabras partidas por
guión al final de renglón quedaban partidas en el Word ("bottle-
necks"). Los 7 archivos no se rompían igual: 2_color_indexed no
tiene xref real (tabla vacía, `/Size 0`, `startxref 0`) y sus 4
streams declaran `/Length 0` frente a 629/1605/62/16 reales;
outlines-split-01-10 tiene el startxref mal y las 50 entradas de
la xref con offsets calculados antes de convertir LF→CRLF (deriva
creciente por objeto), y sus streams declaran /Length 45 frente a
48 reales; outlines-with-loop y various-updates-updated, el mismo
patrón; 017-unreadable-meta-data es físicamente irrecuperable
(faltan los objetos 79–174, incluido el árbol de páginas entero;
pdftotext extrae 0 palabras); 019 y 022 solo tienen la xref rota.

**Reparación tolerante de xref/trailer (`pdf_entrada.rs`)**: cuando
la carga estricta falla, la carga pasa por tres intentos (estricta
→ reparación de generación de la v0.6 → reparación completa) dentro
del `atrapar_panico` existente. La reparación completa escanea el
archivo buscando los marcadores `N 0 obj` (última aparición gana;
con chequeo de límite y de contenido plausible) y, por objeto,
recalcula el `/Length` real de cada stream (bytes desde después
de `stream<EOL>` hasta justo antes del EOL previo a `endstream`,
con `endobj` a menos de 16 bytes de blancos detrás; maneja
`/Length` directo, indirecto (`N G R`, que se reescribe a directo)
y ausente, y parches aplicados de atrás adelante para no mover los
offsets). Luego busca la raíz (último trailer con /Root; si no hay
ninguno, el catálogo por su `/Type /Catalog` entre los objetos
escaneados) y reconstruye desde cero la tabla xref (entradas
canónicas de 20 bytes, `/Size` = mayor objeto + 1 o el /Size del
trailer con tope 200.000) y el trailer (sin /Prev) con `startxref`
y `%%EOF` nuevos. La reparación solo se acepta si lopdf carga el
resultado y trae al menos una página; los bytes efectivos (reparados
o no) son los que se usan después para descifrar, así que un
cifrado con la xref dañada también se abre. El reporte avisa:
"El PDF traía la tabla de referencias (xref) dañada y se reparó
para poder leerlo (N objetos recuperados)". **Guarda de contenido**:
si hubo que reparar y la extracción no recupera contenido legible
(texto, imágenes, dibujos o campos de formulario) en ninguna
página, la reparación se rechaza con "la reparación no recuperó
contenido legible" — sin esta guarda, 5 archivos deliberadamente
rotos resucitaban como un Word con el marcador inventado como
único contenido (T02-03_010, T02-05-01_015, fuzz 15983, 68668,
99999e). Un PDF en blanco legítimo no pasa por aquí: su carga
estricta funciona. Verificado: los 6 recuperables convierten con
el contenido exacto (2_color **10 = 10** palabras; outlines-split
**20 = 20**; outlines-with-loop **60 = 60**; various-updates
**1 = 1**; 019 **0 = 0, 1 imagen**; 022 **5 = 5, 1 imagen**);
017 sigue fallando limpio (error, sin pánico ni cuelgue), como
debe. Sintéticos (`prueba/generar_prueba_v016.py`): xref con
offsets desplazados 7, xref ausente sin trailer con /Root (se
rescata por el catálogo), xref desplazada + /Length corto, y
basura aleatoria que falla limpio.

**Figuras de ancho completo entre columnas (`reconstruccion.rs`,
`pdf_a_word.rs`)**: el bucle de grupos solo asignaba a cada grupo
las imágenes cuyo centro-x caía dentro de él y el resto se
descartaba en silencio. Ahora se lleva un `HashSet` de índices
usados (una imagen en el borde compartido por dos grupos ya no se
emite dos veces) y, tras el bucle, las restantes salen como su
propio bloque que abarca las columnas, insertadas por su y con el
resto de la página (mismo patrón que los cuadros de texto y los
dibujos restantes), antes de la rama de página sin texto para no
duplicar. El reporte dice "Imágenes de ancho completo entre
columnas: N". Verificado con sintético (dos columnas de texto con
las líneas desplazadas 7 pt para que no parezcan tabla, e imagen
de 412 pt centrada en el canal): **1 imagen recuperada**,
72 = 72 palabras, 0 tablas. Hallazgo: el "30 figuras perdidas en
2404" de la v0.13 no se reproduce — pdfimages cuenta **712**
colocaciones de imagen en ese PDF y el motor convierte las 712
(835 media, verificación 19.469 PDF vs 20.048 Word; el aviso de
+591 es el ya conocido de los papers con mucha matemática).
En evolución la mejora recupera **2 colocaciones** (las fotos de
las dos últimas diapositivas, diapositivas sin texto) que la v0.15
colocaba por la rama de página sin texto; el contador las marca
ahora como ancho completo y la media sigue en 14.

**Palabras partidas por guión (`reconstruccion.rs`,
`verificacion.rs`)**: `guion_final_partido(fin_previo,
inicio_siguiente)` — el texto anterior termina en `-`, U+2010 o
guión blando U+00AD precedido por una letra, y el siguiente
empieza por minúscula — quita el guion y pega sin espacio. Se
aplica en `parrafo_de_lineas` (párrafos) y en
`unir_lineas_envueltas` (celdas de tabla), y la verificación
(`palabras_pdf`) aplica la misma regla al contar el lado PDF para
no avisar en falso (el comentario que decía que los guiones NO se
unían quedó corregido). NO se unen: continuación con mayúscula
("Madrid-" + "Barcelona"), dígito ("1-" + "2"), ni compuestos con
el guion en medio de la línea ("bien-estar"). Verificado con
sintético: "La **bottlenecks** se rompio en el suelo",
"Madrid- Barcelona es una ciudad grande", "El bien-estar es
importante siempre", "rango 1- 2 es un numero pequeno",
verificación 25 = 25.

**2501.02747v1 (ítem 4, sin más que recuperar)**: tras la
corrección de Form XObject de la v0.15, la extracción trae 10.032
de 10.098 palabras de pdftotext (99,3%). El Word tiene 10.516
palabras (v0.15: 10.542; **−26 por unir los guiones**). El exceso
restante son fragmentos de fórmulas y matemáticas dentro de las
figuras (ω, µ, p1, p2…) y 156 glifos sin mapa Unicode (�), no
prosa recuperable: no hay arreglo universal seguro en esta ronda
y queda como límite.

**Corpus**: KillerPDF **98 limpio / 102 avisos / 110 falla** (v0.15:
98/62/150; **40 archivos pasan de falla a avisos, 0 cambios
adversos** — 33 estándares T, 4 de regresión, 3 fuzz), 0 pánicos,
0 cuelgues, 0 .docx inválidos, 8,3 s (v0.15: 7,1 s; la reparación
cuesta ~1,2 s en total). Por categoría: fuzz 76 falla / 3 avisos /
1 limpio (los 3 avisos son archivos que pdfinfo también abre y
cuyo contenido se recupera exacto: 26994 60 = 60; 69969 y 69977e
con el contenido real + el marcador de página vacía que la
verificación avisa); regresión **0 fallas** (47 limpio / 52
avisos); estándares 34 falla / 47 avisos / 50 limpio. Los 34
estándares que siguen fallando son los malformados que deben
fallar (la guarda rechaza los 5 que resucitaban vacíos). py-pdf
**18 limpio / 22 avisos / 1 falla** (v0.15: 18/20/3; solo queda
017, irrecuperable), 0 pánicos, 0 cuelgues, 0 inválidos, 4,3 s.
Regresiones intactas: calificaciones **128/128 celdas idénticas**,
**5/5 subrayados**, Arial en 146/146 corridas, tablas (21,6) +
(1,2), verificación 252 = 252; simposio **4 tablas
[(4,2),(9,3),(16,3),(5,3)]**, verificación **603 = 603**, 1 H1 /
2 H2 / 1 H3, idioma es-MX, sin TOC, enlace Zoom; evolución **66
Heading 1**, 2 formas nativas (bodyPr ×2), 2 dibujos rasterizados,
0 BFBFBF, sin TOC, enlace YouTube intacto, 21 pageBreakBefore, 14
media, verificación 694 vs 671; 004 LaTeX **2.603 = 2.603**;
DOCX→PDF: **7 páginas**. Render LO: simposio 5 pp, evolución
26 pp (2 páginas vacías de derrame con las fotos de las dos
últimas diapositivas; el contenido es el mismo que en v0.15 y el
conteo LO de v0.15 no quedó registrado, así que el cambio no se
puede atribuir a una sola versión), calificaciones 1 p.

**Versión del reporte**: el encabezado del CLI dice v0.16. El
binario release queda en **8.666.224 B** (8,27 MiB): +38.776 B
sobre la v0.15 (+0,45%), sin dependencias nuevas; stripped
7.061.616 B (lo que iría en la app). Código: 23.316 líneas,
935 KB. Límites que quedan: cifrado AES-256 (V=5/R=5-6) no
soportable por lopdf 0.31; contraseñas de los 4 cifrados del
corpus desconocidas; /Length indirecto a objeto inexistente no se
repara (queda el error limpio); un archivo cuya carga estricta
funciona pero deja una página sin contenido por /Length corto NO
dispara la reparación (solo se repara cuando la carga falla);
etiquetas /PageLabels solo se leen y reportan (pgNumType
pendiente); rol Table/Caption sin usar; /Lang a nivel de
documento, no por corrida; páginas giradas sin etiquetar siguen
aproximadas; el marcador "[Página sin texto convertible en esta
versión]" (7 palabras) sigue apareciendo en páginas vacías
legítimas; 268346 se recupera parcial (verificación 12.939 vs
12.960; pdftotext cuenta 22.514 porque separa cada punto de los
puntos suspensivos como palabra — 9.588 de la diferencia son eso
—, el contenido real recuperado es ~97%).

## Alcance de la v0.15 (PDF a Word: Paquete C — formularios, capas, adjuntos, cifrado, destinos; más validación del XML, dibujos densos y texto en Form XObject)

**Problema**: lo interactivo de un PDF se perdía en silencio. Los
valores de los formularios ("Alice", "Bob") no llegaban al Word;
el contenido de las capas ocultas se extraía igual que el visible;
los adjuntos se ignoraban; un PDF cifrado daba un Word vacío sin
avisar (y encima el reporte no mostraba el aviso: un bug borraba
los avisos anteriores a la reconstrucción, así que el 005 cifrado
se clasificaba LIMPIO con 0 palabras); los destinos /GoTo no eran
enlaces; y la mayor pérdida real de contenido — ~5.500 palabras
en 2501.02747v1 — venía de un bug en la ejecución de los Form
XObject que vaciaba las fuentes tras el primer formulario de cada
página. Además, los mapas y papers densos explotaban en miles de
formas e imágenes (GeoTopo: 10.352 dibujos + 1.658 formas).

**AcroForm → controles de contenido (`pdf_entrada.rs`,
`reconstruccion.rs`, `docx_salida.rs`)**: `leer_campos` recorre
/AcroForm /Fields en profundidad (heredando /FT, /V, /T y /Ff por
la cadena de padres; los widgets a veces SON el dict del campo y
a veces heredan de /Parent) y devuelve `CampoFormulario` (nombre
completo con los /T unidos por puntos, tipo Texto/Casilla/Radio/
Combo/Lista/Botón, valor, opciones, rectángulo, tamaño del /DA,
seleccionado). Los valores llegan como cadena con
`cadena_pdf_a_str` (UTF-16BE con BOM) o como nombre; los bits
de /Ff distinguen pushbutton (1<<16), radio (1<<15) y combo
(1<<17); las opciones del radio salen de /AS de los hijos.
En `leer_pdf`, cada campo con valor inyecta un `Fragmento` en su
rectángulo (texto: el valor; casilla: "☑"/"☐"; radio: "●"/"○";
botón: se salta; campo vacío: no deja fragmento), con línea base
en el centro vertical del rect + tamaño×0,35 para agruparse con
su etiqueta y `campo_formulario: Some(nombre)`. Las anotaciones
Widget ya no se añaden a la lista de anotaciones (son campos, no
"anotaciones sin equivalente"). `Corrida` lleva el campo y
`mismo_formato` exige el mismo campo para fusionar corridas; el
escritor envuelve las corridas seguidas del mismo campo en
`<w:sdt><w:sdtPr><w:id/><w:tag w:val="nombre"/></w:sdtPr>
<w:sdtContent>…</w:sdtContent></w:sdt>` con ids únicos
(`Ctx.id_sdt`). El reporte dice "Campos de formulario (AcroForm):
N con valor (controles de contenido), M vacíos, K botones sin
valor" con detalle capado a 20 líneas, y avisa de los vacíos y
los botones. Verificado: 012 → **6 w:sdt** (tags 'First Name',
'female' ×2, 'gdpr', 'other', 'First Name_2'), texto "First Name
Alice … Gender: ○ ○ Female Male … ☐ Agree … ☐ Other Bob",
verificación **24 = 24 palabras** (antes 4); 010 → 1 w:sdt
(tag 'Check', "Check ☐"), 5 = 5. Hallazgo previo: los valores
NO están en el contenido de la página (pdftotext los muestra
porque lee las apariencias /AP, que el motor no ejecuta), así
que inyectar /V no duplica nada.

**Capas OCG (`pdf_entrada.rs`)**: `leer_visibilidad_ocg` lee
/OCProperties (/OCGs, /D /OFF y /ON, /D /BaseState, entradas /AS
de vista y /Usage /View /ViewState por capa; por defecto
visible) y `evaluar_ocmd` resuelve /OCMD (/P AllOn/AnyOn/AllOff/
AnyOff; con /VE no se evalúa → visible, para no ocultar lo
indecidible). `leer_pagina` construye el mapa nombre→id de
/Properties; el intérprete lleva `pila_oc` y `oc_oculto` (BDC/EMC
apilan y desapilan; /OC por nombre o dict en línea) y
`mostrar_texto`, `dibujar_xobject` y `pintar_trazado` saltan el
contenido cuando `oc_oculto > 0` (el trazado se limpia igual);
`ejecutar_forma` guarda y restaura la pila y fusiona las
/Properties del formulario. El reporte dice "Capas (OCG): N en
total, M ocultas" con sus nombres y "Contenido descartado por
estar en capas ocultas: K fragmento(s)/imagen(es)". Verificado
con un sintético (`prueba/generar_prueba_v015.py`: 2 capas, 1 en
/D /OFF): el texto oculto se descarta, los 2 visibles presentes,
verificación **9 = 9 palabras**; 029 real: **6 capas, 0 ocultas**,
12 = 12 palabras, "Sources: Esri" y "Miles" presentes.

**Adjuntos (`pdf_entrada.rs`, `pdf_a_word.rs`)**: `leer_adjuntos`
recorre /Names /EmbeddedFiles (con /Kids recursivo) y /AF del
catálogo; el nombre sale de /UF o /F y el stream de /EF /UF o
/EF /F (`decompressed_content()` con fallback a contenido crudo).
`convertir_pdf_a_word_archivo_con_contrasena` los extrae a la
carpeta hermana `<salida sin .docx>_adjuntos/` con nombres
saneados (solo nombre base, sin separadores ni "..", solo
[A-Za-z0-9._- ()]) y sin sobrescribir (añade " (2)" antes de la
extensión); avisa si un adjunto no se pudo escribir. El reporte
dice "Adjuntos (EmbeddedFiles): N archivo(s) incrustado(s)" con
nombre y tamaño, y "Extraídos junto al Word en la carpeta …
(N de N)". Verificado: 025 → "image.png (6669 B)", extraído
**byte a byte idéntico** al original (`cmp`); sintético
(`prueba/adjunto.pdf`, nota.txt de 37 B): extraído idéntico.

**Cifrado (`pdf_entrada.rs`, `pdf_a_word.rs`, `src/bin/nwish.rs`)**:
lopdf 0.31 sí trae `Document::decrypt(password)` (reemplaza
strings y streams cifrados por su contenido descifrado) e
`is_encrypted()`; su `get_encryption_key` solo soporta V=1/2 y
R=2/3 (RC4 estándar), NO V=4/5 ni R=5/6 (AES-256). `leer_pdf_con_
contrasena(bytes, Option<&str>)` (`leer_pdf` es wrapper con
None): si el PDF está cifrado, prueba en orden la contraseña
dada por el usuario y luego "", "user", "owner", "password",
"test" (cada intento recarga el documento); si ninguna funciona,
devuelve `PdfLeido` vacío pero marcado (`cifrado: true,
cifrado_sin_contrasena: true`, `paginas_totales` = nº real de
páginas). El reporte muestra "PDF cifrado: sí (se abrió con
contraseña)" o "PDF cifrado: sí, y no se pudo abrir (hace falta
la contraseña)", y el aviso claro: "Este PDF está cifrado y no
se pudo leer su contenido: hace falta la contraseña. El documento
Word quedó vacío (sin texto, tablas ni imágenes). Vuelve a
convertir indicando la contraseña del PDF." CLI: `nwish pdf-a-word
entrada.pdf salida.docx [--password <pw>]`. Se probaron ~30
contraseñas candidatas en los 4 cifrados del corpus — ninguna
funcionó; el manifiesto de contraseñas del repo KillerPDF no está
en los zips descargados. Tipos medidos: Standard40 V=1 R=2
(soportable con la contraseña correcta, desconocida); 005 V=2 R=3
Length=128 (soportable con contraseña, desconocida); AES256 V=5
R=5 y emoji V=5 R=6 (NO soportables por lopdf 0.31). El mecanismo
se probó de extremo a extremo con un PDF cifrado propio
(`/tmp/cifrado-hola.pdf`, RC4-40 V=1 R=2, contraseña "hola",
construido en Python con el algoritmo 3.2 del PDF: RC4 + MD5,
`/O`, `/U`, `/ID`, streams cifrados con clave por objeto): con
`--password hola` el contenido se lee ("Hola cifrado"),
verificación **2 = 2 palabras**; con contraseña incorrecta falla
limpio `Decryption(IncorrectPassword)`; sin contraseña: 0
palabras, aviso claro y **sin el marcador inventado** (con 0
páginas no hay placeholder). 005: mismo aviso claro, 0 = 0.

**Destinos y enlaces internos (`pdf_entrada.rs`,
`reconstruccion.rs`, `docx_salida.rs`)**: `leer_destinos` lee el
dict /Dests del catálogo y el árbol /Names /Dests (con /Kids) y
`resolver_destino` acepta array [ref-página …] o [nº 0-based …],
dict con /D y nombre (Name o String). `leer_pagina` resuelve
/Link con /A /GoTo (/D nombre o array) o /Dest directo; el
emparejamiento por rect marca `Fragmento.enlace_interno =
Some("dest_N")`. `reconstruir(paginas, destinos_paginas)` inserta
un `Bloque::Marcador` al inicio de los bloques de cada página
destino (posición 1 en la portada, para no romper que el escritor
consume el bloque 0 como imagen de portada). El escritor emite
`<w:hyperlink w:anchor="dest_N" w:history="1">` (sin r:id) para
las corridas seguidas con el mismo marcador y un par
`<w:bookmarkStart w:id w:name/><w:bookmarkEnd/>` vacío en el
párrafo de destino; los marcadores pendientes se consumen al
inicio del siguiente párrafo (también en el párrafo mínimo de
Tabla y en SaltoPagina, que aplaza el salto si hay un Marcador
detrás) y se vacían al final en un párrafo mínimo si la página
destino está vacía. Solo se enlazan destinos que el PDF sí
tiene: sin índice inventado (el TOC sigue eliminado para
siempre). El reporte dice "Enlaces internos (/GoTo): N
distintos, con M marcador(es) de destino". Verificado con un
sintético (`prueba/enlaces-internos.pdf`: 2 páginas, 2 GoTo —
uno explícito [pág. 2 /Fit] y otro por nombre "cap2"): 1
`<w:hyperlink w:anchor="dest_2">` con AMBOS textos, 1
bookmarkStart tras el pageBreakBefore, verificación **11 = 11
palabras**. Nota: el 010 muestra "0 distintos, con 1
marcador(es)" — un destino con nombre huérfano (ningún enlace
apunta a él; el destino SÍ existe en el PDF, probablemente en un
object stream comprimido, así que el marcador no es inventado).

**Etiquetas de página — lectura y reporte**: `leer_etiquetas_
pagina` lee /PageLabels /Nums (pares índice 0-based + dict /S
/P /St, con `a_romano` y `a_alfabetico`) y el reporte dice
"Etiquetas de página (/PageLabels): N rango(s): pág. X:
"etiqueta", …". Decisión: Word no tiene etiquetas por rango (su
equivalente sería pgNumType por sección, que exigiría forzar
cortes de sección y cambiaría la paginación) — se leen y se
reportan; la conversión a pgNumType queda pendiente.

**Validación del XML de salida (`docx_salida.rs`)**:
`validar_xml` recorre cada parte `.xml` con quick-xml
(`check_end_names = true`) y barre bytes de control ilegales
(0x00–0x08, 0x0B, 0x0C, 0x0E–0x1F; solo \t \n \r permitidos);
`escribir_docx` valida cada parte antes de empaquetar y devuelve
Err claro si una sale inválida (nunca más un .docx inválido,
clase del bug P0 de la v0.11). 4 pruebas unitarias nuevas en
`src/docx_salida.rs` (`#[cfg(test)] mod pruebas`: válido pasa,
desbalanceado falla, byte de control falla, tabulador/salto
pasan) — `cargo test --release --lib`: **4/4 ok**.

**Agrupar dibujos densos (`pdf_entrada.rs`)**:
`agrupar_dibujos_densos`, llamado en `leer_pagina` tras
`filtrar_dibujos_consumidos()` (las reglas de tabla ya están
fuera): union-find por barrido en x; se unen trazos con hueco
entre cajas ≤ **20 pt** en ambos ejes y **misma pintura**
(color_trazo, grosor_pt, color_relleno, con_trazo, con_relleno);
un racimo de **≥20 dibujos** sale como UN dibujo rasterizado en
la caja unión (subcaminos desplazados a coordenadas locales;
forma=None; orden=mínimo). No se agrupan: rectángulos (posibles
bordes de cuadro de texto) ni dibujos de más de 100 pt de lado
(reglas largas, ejes). El reporte dice "Dibujos densos
agrupados: X trazos en Y racimo(s) rasterizado(s)". Verificado:
GeoTopo: **10.352 dibujos + 1.658 formas → 4.549 rasterizados +
1.335 formas; 5.942 trazos en 114 racimos**; media en el .docx
4.559 (antes ~10.382), verificación de medios **4.559 = 4.559**,
tiempo 2,1 s (era 2,31 s en v0.14). 2404: solo **21 trazos en 1
racimo** (1.163 → 1.151 formas) — medido con sonda: 1.316
dibujos, 1.154 con forma, 630 líneas, 334 rects, 133 largos
(>100 pt); la mayor clave de pintura son 360 trazos negros 0,5 pt
repartidos por las 33 páginas (figuras dispersas, huecos >20 pt)
— el agrupamiento actúa donde hay densidad real (mapas) y no
fuerza la fusión de trazos dispersos. El 029 pasó de 90 a 13
imágenes esperadas (89 dibujos del mapa agrupados en racimos),
verificación 13 = 13.

**Texto en Form XObjects — bug raíz encontrado y corregido
(`pdf_entrada.rs`)**: 2501.02747v1 perdía ~5.500 palabras porque
`ejecutar_forma` usaba `take()` + `replace()` para fusionar
fuentes y XObjects del formulario: guardaba como "viejas" las
tablas **ya vaciadas por el `take()`**, así que tras ejecutar el
**primer** Form de una página, `self.fuentes` y `self.xobjects`
quedaban vacíos — todo el texto posterior se perdía en silencio
(fuente no cargada) y los formularios siguientes no se
encontraban. Segundo bug en el mismo sitio:
`decompressed_content()` de lopdf devuelve Err cuando el stream
no trae filtro (cero filtros → `output.ok_or(Error::Type)`);
`ejecutar_forma` hacía `Err(_) => return` silencioso. Arreglos:
(a) fallback a `stream.content.clone()` cuando
`decompressed_content()` falla (mismo patrón ya usado para CMaps
ToUnicode sin comprimir en v0.12); (b) clonar las tablas viejas
ANTES de fusionar (`let fuentes_viejas = self.fuentes.clone();
self.fuentes.extend(fuentes_extra);` y lo mismo para xobjects)
en vez de take+replace; (c) `#[derive(Debug, Clone)]` en
`InfoFuente`. Reproducido primero con un PDF mínimo hecho a
mano (texto directo + texto en Form XObject). Resultados:
fragmentos por página en 2501: pág. 3: 2→130, 5: 42→254,
6: 23→225, 7: 5→139, 9: 33→130, 10: 15→105, 11: 1→54, 13: 8→118.
Verificación 2501: **10.032 palabras en el PDF (antes 4.601;
pdftotext 10.098) vs 10.414 en el Word**; tablas 20→42 (229
filas); 191 imágenes = 191 esperadas. El aviso "+392 palabras
más" restante es en su mayoría artefacto de tokenización: el
diff de multiconjuntos muestra que sobran sobre todo letras
sueltas y fragmentos de palabras partidas por guion dentro de
figuras, y faltan las mismas palabras unidas — NO contenido
inventado. La extracción real quedó en ~99,3% (10.032/10.098).
Simposio intacto tras el arreglo: 4 tablas, 603=603.

**Bug del aviso borrado (`pdf_a_word.rs`)**: `reporte.avisos =
rep_rec.avisos;` sobrescribía los avisos del reporte con los de
la reconstrucción, borrando TODOS los avisos añadidos antes
(cifrado, campos de formulario, páginas giradas). Solo
sobrevivían los añadidos después (verificación, regiones
degradadas). Bug **preexistente** (v0.14 y anteriores): por eso
el 005 cifrado salía "vacío sin aviso" y se clasificaba LIMPIO
en v0.14. Arreglo: `reporte.avisos.extend(rep_rec.avisos);` +
texto del aviso de vacíos corregido (los campos vacíos no dejan
ningún control, así que "salen como controles vacíos" era falso).
Verificado: 005 muestra "Avisos: - Este PDF está cifrado…";
AcroFormForMerge muestra "Avisos: - 2 campo(s) de formulario
están vacíos…".

**Marcador de página vacía en páginas solo-formulario
(`reconstruccion.rs`)**: el marcador inventado "[Página sin
texto convertible en esta versión]" (7 palabras) aparecía en
páginas que solo tienen campos de formulario vacíos (0 palabras
en el PDF, 7 en el Word). Arreglo: `PaginaExtraida.tiene_campos`
(marcado en `leer_pdf` desde `pdf.campos`); la rama de página
vacía ahora exige `!pagina.tiene_campos`. Verificado:
AcroFormForMerge → verificación **0 = 0** (antes 0 vs 7), aviso
de vacíos presente, el .docx abre en python-docx (0 párrafos).

**Incidente GeoTopo.pdf**: `prueba/corpus-py-pdf/009-pdflatex-
geotopo/GeoTopo.pdf` resultó ser un ZIP (.docx de Nwish con
10.174 archivos media) — una conversión se ejecutó con la ruta
de salida igual a la de entrada y sobrescribió el PDF original
con su propio .docx. El corpus py-pdf es un clon git: `git
status` mostró solo ese archivo modificado; restaurado con
`git checkout -- 009-pdflatex-geotopo/GeoTopo.pdf` → PDF válido
de nuevo (5.321.132 B, %PDF-1.5). Ningún otro archivo del corpus
estaba modificado.

**Corpus (re-corridos completos, 2026-12-03 ~01:00)**:
KillerPDF (310): **98 limpios / 62 avisos / 150 fallan**
(v0.14: 100/60/150), 7,1 s (v0.14: 5,9 s), **0 pánicos, 0
timeouts, 0 .docx inválidos**. py-pdf (41): **18 limpios / 20
avisos / 3 fallan** (v0.14: 20/18/3), 4,3 s, **0 pánicos, 0
timeouts, 0 .docx inválidos**. Los limpios bajan porque los
avisos que el bug borraba ahora afloran (6 archivos pasan a
avisos: 2 ex-cuelgues Unicode cifrados, 2 AES-256, 1 nota al pie
sin referencia, 1 con 39 campos vacíos) y 4 de formulario pasan
de avisos a limpios (sus valores ya convierten). Los que fallan
no cambian (150 y 3, los mismos rotos de siempre + los 3 de
xref 017/019/022). Archivos clave: 010 → "1 con valor, 1
vacíos, 1 botones", 1 marcador huérfano, 5=5; 012 → "6 con
valor, 3 vacíos, 0 botones", 24=24; 025 → adjunto listado,
102=102, LIMPIO; 029 → "Capas (OCG): 6 en total, 0 ocultas",
12=12, 13 imágenes = 13 esperadas; 005 → aviso de cifrado,
0=0.

**Regresiones (verificadas 2026-12-03 ~01:03)**: calificaciones
**128/128 celdas idénticas** al Word original verdadero, **5/5
subrayados**, **Arial**, verificación 252=252. Simposio: 4
tablas [(4,2),(9,3),(16,3),(5,3)], 603=603, **1 H1 / 2 H2 /
1 H3**, idioma es-MX, sin TOC. Evolución: **66 Heading 1**, 2
formas nativas (bodyPr ×2), 2 dibujos rasterizados, 0 BFBFBF,
sin TOC, enlace YouTube intacto, 21 pageBreakBefore, 14 media,
verificación 694 vs 671. 004 LaTeX: **2.603 = 2.603**. DOCX→PDF:
**7 páginas**. Generadores sintéticos nuevos:
`prueba/generar_prueba_v015.py` (PDF hechos a mano, sin
dependencias): `pdf_ocg_oculta()`, `pdf_enlaces_internos()`,
`pdf_adjunto()`.

**Versión del reporte**: el encabezado del CLI dice v0.15. El
binario release queda en **8.627.448 B** (8,23 MiB): +188.200 B
sobre la v0.14 (+2,2%), sin dependencias nuevas. Límites que
quedan: cifrado AES-256 (V=5/R=5-6) no soportable por lopdf
0.31; contraseñas de los 4 cifrados del corpus desconocidas
(el manifiesto de contraseñas no está en los zips descargados);
campos de formulario vacíos y botones no se convierten (se
avisa); etiquetas /PageLabels solo se leen y reportan (pgNumType
pendiente); la verificación no ve lo que la extracción pierde
(quedan las 30 figuras de ancho completo entre columnas de
2404 y las palabras partidas por guion); reparación de
xref/trailer pendiente para la siguiente ronda (aprobada por el
usuario junto con figuras de ancho completo + unir guiones);
rol Table/Caption sin usar; /Lang a nivel de documento, no por
corrida; páginas giradas sin etiquetar siguen aproximadas.

## Alcance de la v0.14 (PDF a Word: Paquete B — estructura etiquetada: roles, orden de lectura, Alt, Lang)

**Problema**: el orden de lectura en páginas giradas era el
pendiente más antiguo del motor y los títulos se inferían solo por
tamaño y negrita. Un PDF etiquetado ya trae esa información en su
árbol de estructura (/StructTreeRoot): qué es título y de qué
nivel, qué es párrafo, en qué orden se lee el documento, qué
descripción tiene cada figura y en qué idioma está escrito. El
motor no la leía.

**Árbol de estructura (nuevo módulo `src/estructura.rs`)**:
`leer_estructura` recorre /StructTreeRoot en profundidad (guarda
de ciclos por objeto visitado, límite de profundidad 128) y
resuelve los roles por /RoleMap (hasta 4 saltos: `Chapter → Sect`).
Cada elemento queda anotado por (página, MCID) con su rol
(H1/H2/H3/Título/P/Figura/Tabla/Caption/Cita/Lista/Otro), su orden
de documento y, en figuras, su /Alt y su /Lang. El recorrido acepta
/K como entero MCID, como arreglo (enteros, dicts MCR, StructElems
y dicts OBJR mezclados), como StructElem directo y como dict MCR
(con o sin /Type, con /Pg heredado del ancestro); los dicts OBJR
anotan el objeto referenciado (/Obj) para las figuras que son
anotación o XObject. El idioma es el de la mayoría del contenido
(es → es-MX, en → en-US, la etiqueta con región se conserva); si
no hay /Lang en el contenido, el del catálogo; si no hay nada,
es-MX. Verificado con la sonda `examples/probar_estructura.rs`:
simposio 425 elementos, idioma es-MX (el contenido en español
manda sobre el "en" del catálogo); evolución 763 elementos, es-ES;
030-tagged-pdf 11 elementos, en-US, con la figura descrita como
"Eight coloured squares in two rows" (vía OBJR, sin MCID en la
imagen).

**MCID en el intérprete (`pdf_entrada.rs`)**: el tokenizador ahora
parsea los diccionarios (`Token::Dict` con sus entradas; cap de
10.000) y el intérprete lleva una pila de contenido marcado: BDC y
BMC empujan el MCID (del dict en línea `<< /MCID n >>` o del nombre
buscado en Resources /Properties) y EMC lo saca. Cada fragmento de
texto y cada imagen queda marcado con su MCID; `ejecutar_forma`
guarda y restaura la pila entera porque los Form XObject tienen su
propio espacio de MCID. Al final de `leer_pdf`, el árbol se
cruza con los fragmentos (orden, rol) y con las imágenes
(descripción por MCID o por /Obj).

**Títulos por rol (`reconstruccion.rs`)**: un rol H1/H2/H3/Title
promueve el párrafo a ese nivel de título (nuevo estilo
`Titulo3`, que solo se alcanza por rol, nunca por tamaño). Un rol
P **no degrada** un texto grande a Normal: los títulos de las
diapositivas de PowerPoint van etiquetados P (en evolución, el
título de la pág. 3 "FACTORES QUE AFECTAN EL PROCESO DE
EVOLUCIÓN" es P y debe seguir siendo Heading 1). Sin rol, el
tamaño manda como antes. Verificado: simposio 1 H1 / 2 H2 / 1 H3
por rol — el H3 es la línea "14:35–15:20 · Sala del Simposio ·
Algunos problemas actuales…", que en v0.13 salía Normal; los H2
son "Programa general" y "Mesa de trabajo" (los mismos que en
v0.13 por tamaño); "Conferencias magistrales del Simposio" lleva
rol H2 en el árbol pero es la fila de título de la tabla 1, así
que no cuenta como párrafo. Evolución: 13 títulos por rol H1
(los otros 53 siguen por tamaño; 66 en total). 030: 2 H1 por rol
("Structure destinations", "A figure").

**Orden de lectura por el árbol**: en `agrupar_lineas`, si al
menos la mitad de los fragmentos del grupo trae orden de
estructura, las líneas se ordenan por ese orden (los fragmentos
sin marcar interpolan al orden del fragmento marcado más cercano
por y; si no hay ninguno cerca, van al final) y si no, por
coordenadas (y, x) como antes. Verificado con un PDF sintético
(`prueba/crear_pdf_orden.py`: dos párrafos con el orden del árbol
al revés del orden de dibujo): **el .docx sale en el orden lógico
"Texto de abajo, Texto de arriba" con /Rotate 0, 90, 180 y 270**,
mientras pdftotext da el orden de coordenadas ("Texto de arriba"
primero). Y en el 030 girado con `examples/girar_pagina.rs`
(90/180/270): mismo orden de párrafos que sin girar, 29 = 29
palabras y **sin aviso de página girada** (el aviso solo sale
ahora en páginas giradas sin cobertura de estructura).

**Regresión encontrada y corregida en la ronda (tablas del
simposio)**: el primer v0.14 sacó 11 tablas (17 filas) en vez de
4 (29 filas) y 25 párrafos en vez de 8. Bisectando (solo el orden
por árbol desactivado) volvió a 4 tablas / 29 filas: la causa era
el orden. Las celdas de una fila de tabla están a distinta altura
(la celda de hora está centrada verticalmente, y=128.8, mientras
el título está en y=108.3/119.5 y la afiliación en 140.3/149.8), así
que las líneas ordenadas por el árbol tienen y no monótona y el
escaneo de regiones se partía (huecos de −20.5 y +30.8 pt). Arreglo
(`reconstruir_pagina`): si el grupo parece tabla (2+ segmentos,
sin marcador de lista) y su y no es monótona (tolerancia 2.5 pt),
sus líneas se ordenan por (y,x); en diapositivas (`sin_tablas`)
nunca se reordena. Razonamiento: la detección de tablas es
geométrica por naturaleza; el orden del árbol manda en el texto
que fluye, no en la geometría interna de una tabla. Verificado
después del arreglo: simposio 4 tablas [4,9,16,5] (29 filas), 8
párrafos, interlineado 1.22×/1.39×, después 6.0 pt — todo idéntico
a v0.13; verificación 603 = 603.

**/Alt e idioma (`docx_salida.rs`)**: la descripción de la imagen
va en `descr` tanto en `wp:docPr` (donde la lee LibreOffice) como
en `pic:cNvPr` (donde la muestra Word); el idioma va en `w:lang`
de styles.xml (antes fijo es-MX). Verificado: 030 con descr
"Eight coloured squares in two rows" en los dos sitios y lang
en-US; evolución con 2 imágenes con descripción ("Resultado de
imagen de evidencias evolutivas") y lang es-ES; simposio lang
es-MX. El reporte nuevo dice "PDF etiquetado: sí (N elementos de
estructura; idioma: …)", "Orden de lectura por estructura: X de
Y páginas", "Títulos por rol (H1/H2/H3): a/b/c" e "Imágenes con
descripción (/Alt): n".

**Versión del reporte**: el encabezado del CLI decía v0.13; ahora
dice v0.14. El binario release queda en 8.439.248 B (8,05 MiB;
6.864.656 B sin símbolos): +68.784 B sobre la v0.13, sin
dependencias nuevas.

**Verificación completa de la ronda**: KillerPDF (310 archivos,
re-corrido entero con `correr-pruebas.py`): **100 limpios / 60
con avisos / 150 fallan** (v0.13: 100 / 60 / 150), 5,9 s en total;
**0 archivos cambian de clase**; **0 pánicos, 0 colgados**:
23642-mod sigue dando error limpio rc=1, los 2 Unicode terminan
en 0,01 s. Corpus py-pdf (41 PDF, corredor nuevo
`correr-py-pdf.py` con el mismo clasificador): **20 limpios / 18
con avisos / 3 fallan** (v0.13: 20 / 18 / 3), **0 .docx
inválidos** y los mismos 3 fallos conocidos de xref/trailer (017,
019, 022); el 005 cifrado sigue saliendo vacío sin avisar
(clasificado LIMPIO por el corredor: hueco conocido del Paquete
C). Conejillo de indias (4 tablas/29 filas, verificación 603 =
603 palabras, "Mesa de trabajo" con `pageBreakBefore`): 0 formas
y 0 dibujos, sin índice, títulos por rol 1/2/1, idioma es-MX.
Reporte de calificaciones desde el PDF de Word: 128/128 celdas
idénticas al Word original verdadero, Arial, 5 subrayados como
`w:u`, 1 página, verificación 252 = 252. Diapositivas
(evolucion.pdf): 66 títulos Heading, 2 formas nativas (las "||",
bodyPr ×2), 2 dibujos rasterizados (las llaves), 0 tablas, 0
BFBFBF, 21 `pageBreakBefore`, 11 imágenes, 14 media, fondo
#D9D9C9, sin índice, enlace de YouTube intacto, idioma es-ES, 2
imágenes con descripción. 004 LaTeX: 2.603 = 2.603 palabras. El
lado Word → PDF no se tocó y sigue en v0.5: el documento de
prueba sigue en 7 páginas.

**Límites que deja esta ronda (para la siguiente)**: el rol Table
del árbol no se usa para confirmar la detección de tablas y el
rol Caption tampoco; el /Lang se aplica a nivel de documento, no
por corrida (un fragmento en inglés dentro de un documento en
español no cambia de idioma); las páginas giradas sin etiquetar
siguen con orden aproximado por coordenadas (habibi-rotated: 4 de
16 palabras). El Paquete C (formularios, capas, adjuntos,
cifrado) es el siguiente.

## Alcance de la v0.13 (PDF a Word: precisión — espacios de LaTeX, doble pasada de verificación y filas de tabla por bandas)

**Espacios en LaTeX (medida b del plan de mejora)**: los PDF de
LaTeX perdían ~94% de los espacios (el conejillo 004: 2.437 en el
PDF → 157 en el .docx; las letras estaban todas, las palabras salían
pegadas). Causa medida: pdflatex no emite glifo de espacio (código
32) sino ajustes TJ negativos que mueven el lápiz a la derecha —
huecos de palabra de −266…−280 milésimas de em, de frase de
−576…−733, kerning ≤28 — y el motor aplicaba el ajuste a la posición
sin escribirlo como carácter. Ahora `mostrar_array`
(`pdf_entrada.rs`) convierte el ajuste en espacios: ancho del
espacio de la fuente en milésimas de em (de `/Widths` si lo trae, si
no 250; nunca el ancho por defecto 1000), y si el ajuste negativo
mide ≥ 0,5× ese ancho, inserta 1 espacio (el hueco de frase de TeX
mide ~2,6 espacios sin ser varios) o `round(ratio)` si mide 3 o más.
Verificado: 004 pasa de 157 a **2.594 espacios; 2.603 palabras en el
.docx = 2.603 en el PDF, 0 que falten, 0 que sobren, 0 espacios
triples ni dobles**, texto legible ("Hello, here is some text without
a meaning…"). Los demás LaTeX igual: 006 y 014, 1.412/1.412 palabras;
003, 104/104; 021, 170/170; los títulos de los arXiv del KillerPDF ya
no salen pegados. **Guarda contra memoria infinita (bug encontrado
en la ronda)**: la primera versión colgaba el proceso por falta de
memoria con `021-pdfa/crazyones-pdfa.pdf` — su fuente trae ancho de
espacio 0, el cociente era infinito y el motor intentaba escribir
infinitos espacios. Ahora el ancho se acepta solo si es positivo (si
no, 250) y el número de espacios por hueco se topa en 10.

**Doble pasada de verificación (medida a del plan: precisión antes
que velocidad)**: después de escribir el .docx, el motor lo relee
del ZIP en memoria (nuevo módulo `src/verificacion.rs`, sin tocar
disco) y lo compara con el PDF original — palabras, tablas e
imágenes — y lo que falte o sobre va al reporte como aviso, con una
línea "Verificación (doble pasada)" siempre visible para que se vea
que el chequeo corrió. Las palabras del PDF se cuentan como las
cuenta el Word: los fragmentos de cada línea se unen con la misma
regla que la reconstrucción (hueco > 0,1× el tamaño = espacio; si no,
se pegan: "09:45" + "–" + "10:45" es 1 palabra, no 3), se saltan los
pies de página (son campo PAGE, no texto) y se aplica el mismo
saneado de glifos ilegales que el escritor (función compartida
`sanear_texto` en `docx_salida.rs`: un glifo que el Word elimina no
es una palabra que falte); las del Word se cuentan por párrafo
uniendo sus corridas (un superíndice en su propia corrida es
"Shih1", 1 palabra, no 2). Los marcadores de lista se restan (Word
los numera solo) y la tolerancia es máx(10, 2%): por encima, aviso
de palabras que faltan o que sobran (contenido duplicado o
inventado); también avisa si las tablas del Word no son las
detectadas, si faltan imágenes, o si el .docx empaquetó menos medios
de los escritos. El coste es una lectura más del .docx (el corpus
KillerPDF pasa de 5,4 s a 9,6 s en 310 archivos; un documento de 100
páginas sigue tardando ~2 s). Verificado: simposio **603 = 603
palabras exactas**, calificaciones 252 = 252, 004 2.603 = 2.603,
evolución dentro de tolerancia (694 frente a 671 con sus marcadores
de lista) — ningún falso aviso en los conejillos. Y la verificación
caza casos reales: `2404.15506v4.pdf` pierde 30 imágenes, 3 PDF
cifrados salen con solo el texto inventado "[Página sin texto
convertible en esta versión]" (14–16 palabras frente a 0 del PDF),
`UMURF-Issue04_2007.pdf` pierde 2 imágenes y `2501.02868v1.pdf` 4.

**Veredicto de la regresión de tablas de la v0.11
(`2501.05722v1.pdf`)**: en el re-corrido v0.12 pasó de LIMPIO a
AVISOS (tablas 12→5, 7 regiones degradadas). Veredicto con
evidencia: **las 7 regiones eran falsos positivos y el umbral se
queda** — son secciones de texto corrido del artículo a dos columnas
(Introducción, 2.4, 2.5, 3, 3.2, 3.3, 4) que el detector por
alineación confunde con tablas de 2 columnas; el artículo tiene
exactamente 2 tablas reales (Tabla 1 y Tabla 2, págs. 7–8) y ambas
están en el .docx. La caída de `<w:p>` de 261 a 179 no es texto
perdido: el contador suma también los párrafos dentro de las celdas.
Pero la investigación encontró dos defectos reales, ambos corregidos
en esta ronda. (a) **Filas fusionadas en tablas booktabs**: la Tabla
1 salía 2×4 (debía ser 6×4) y la Tabla 2 2×4 (debía ser 4×4) — toda
la fila de datos en una sola celda — porque el estilo booktabs solo
tiene 3 reglas (arriba, medio, abajo) y el código por bandas metía
toda la banda en una fila. Ahora cada banda se parte en filas por
columnas (`region_a_tabla`, `reconstruccion.rs`): una línea abre
fila nueva si choca con la fila actual, no es continuación estricta
(subconjunto estricto de columnas) y trae un segmento en la columna
0 cuando la fila actual ya tiene uno — la columna 0 es el ancla de
la fila (la hora en el simposio, el número en el arXiv). El hueco
vertical NO distingue (en el simposio la línea envuelta y la fila
siguiente miden lo mismo, 19,8 pt a 8,5 pt) y sin el ancla el título
de una conferencia que empieza por encima de su hora se partía en
su propia fila. Verificado: Tabla 1 6×4 y Tabla 2 4×4 exactas;
simposio intacto [(4,2), (9,3), (16,3), (5,3)], 29 filas según el
motor. (b) **Validación de celdas duplicadas**: la tabla 11×2 de la
sección 2.3 parecía duplicar el texto en ambas celdas, pero es un
artefacto de python-docx (una sola celda con `gridSpan=2` la muestra
dos veces); en el XML no hay duplicación, así que la validación
nueva — una fila está duplicada si dos celdas largas (>25
caracteres) dicen lo mismo, y la región se degrada si más de la
mitad de sus filas duplican — no se dispara ahí (correcto) y queda
como red para casos reales.

**Versión del reporte**: el encabezado del CLI decía v0.12; ahora
dice v0.13. El binario release queda en 8.370.464 B (7,98 MiB;
6.808.336 B sin símbolos): +55.456 B sobre la v0.12, sin
dependencias nuevas (quick-xml y zip ya lo eran).

**Verificación completa de la ronda**: KillerPDF (310 archivos,
re-corrido entero con `correr-pruebas.py`): **100 limpios / 60 con
avisos / 150 fallan** (v0.12: 101 / 59 / 150), 9,6 s en total; el
único cambio de clase es un PDF cifrado que pasa de LIMPIO a AVISOS
por la verificación (su .docx solo trae el texto inventado del
marcador de página sin texto); 3 archivos ganan 1–3 tablas cada uno
(2404.15506v4 32→34, SameCidForDifferentCodes 3→4, UMURF 59→62:
regiones que antes colapsaban en una sola fila y ahora pasan como
tablas — son falsos positivos más en archivos que ya tenían decenas,
sin cambio de clase). **0 pánicos, 0 colgados**: 23642-mod sigue
dando error limpio rc=1 en 0,01 s, los 2 Unicode terminan en 0,01 s.
Corpus py-pdf (41 PDF): **20 limpios / 18 con avisos / 3 fallan**
(base v0.10: 7 / 27 / 7), **0 .docx inválidos** y los mismos 3
fallos conocidos de xref/trailer (017, 019, 022). Conejillo de
indias (4 tablas/29 filas, verificación 603 = 603 palabras,
"Mesa de trabajo" con `pageBreakBefore`): 0 formas y 0 dibujos, sin
índice. Reporte de calificaciones desde el PDF de Word: 128/128
celdas idénticas al Word original verdadero, Arial, 5 subrayados
como `w:u`, 1 página, verificación 252 = 252. Diapositivas
(evolucion.pdf): 66 títulos Heading, 2 formas nativas (las "||",
bodyPr ×2), 2 dibujos rasterizados (las llaves), 0 tablas, 0 BFBFBF,
21 `pageBreakBefore`, 11 imágenes, 14 media, fondo #D9D9C9, sin
índice, enlace de YouTube intacto. El lado Word → PDF no se tocó y
sigue en v0.5: el documento de prueba sigue en 7 páginas.

**Límites que deja esta ronda (para la siguiente)**: la verificación
compara los fragmentos extraídos con el .docx, así que no ve lo que
la propia extracción pierde: en `2501.02747v1.pdf` 8 de 13 páginas
salen casi vacías en la extracción (12–153 palabras frente a 600–900
de `pdftotext`, ~5.500 palabras: texto probablemente en Form
XObject, una pérdida silenciosa conocida). Las imágenes cuyo centro
cae fuera de los grupos de columna (figuras a todo lo ancho, en el
canal entre columnas) se pierden en silencio: son las 30 de 2404
(24 centros medidos en el canal). Las palabras partidas por guion al
final de renglón siguen partidas en el Word ("bottle- necks"):
unirlas bien es mejora pendiente del motor. Y en papeles con mucha
matemática o documentos cortos la verificación puede avisar de más
por tokenización (2501.02747v1 +164, 2501.02124v1 +91, kateking +20):
los avisos dicen "puede haber" y hay que leerlos como sospecha, no
como certeza.

## Alcance de la v0.12 (PDF a Word: robustez — sin pánicos ni cuelgues)

**Pánico en lopdf atrapado (bug crítico del corpus KillerPDF)**:
`qpdf__fuzz__qpdf_extra__23642-mod.pdf` cerraba el proceso de golpe
(rc=101): lopdf 0.31 panica en `ObjectStream::new`
(`object_stream.rs:43`, índice 305993 fuera de rango para un trozo de
31192) al leer un flujo de objetos con offsets dañados, y el pánico
viaja por rayon hasta el hilo principal. La carga del PDF
(`leer_pdf`, `pdf_entrada.rs`) ahora va dentro de `atrapar_panico`
(`catch_unwind` con el gancho de pánico silenciado solo durante la
llamada) y el fallo sale como error limpio por el CLI ("El PDF está
dañado y no se pudo leer (tabla de objetos corrupta)", rc=1). Toda la
conversión (`convertir_pdf_a_word`) lleva la misma red de seguridad,
por si lopdf panica en otro punto. Verificado: 23642-mod da rc=1 con
el mensaje limpio en 0.01 s; su gemelo sano 23642.pdf convierte limpio
en 0.01 s.

**Bucle infinito del tokenizador (los 2 PDF Unicode que colgaban el
motor)**: `unicode-corrigendum5-unicode32-once.pdf` y
`unicode-test-U2F874-correct.pdf` (5 KB, cifrados, contenido cifrado)
no terminaban ni en 120 s. Causa raíz, localizada con trazas: el
tokenizador de content streams (`Tokenizador::siguiente`) no avanzaba
ante un `)` o un `{` suelto — caían en el brazo general, donde el
carácter es delimitador y el texto salía vacío sin consumir nada — y
giraba para siempre en el mismo byte (posición 65 del contenido, 12,6
millones de tokens en 5 s). Ahora esos delimitadores se saltan como
`]`/`>`/`}`, y el brazo general tiene una guarda de progreso (si no
consumió nada, avanza un byte y reintenta): el tokenizador siempre
progresa. Además `ejecutar()` lleva un límite de tokens (bytes del
contenido + 1024; un tokenizador correcto nunca produce más tokens
que bytes): si se supera, se corta el contenido y se avisa en el
reporte ("Página N: el contenido estaba dañado o era demasiado
complejo y se procesó solo en parte"). Verificado: los 2 Unicode
terminan en 0.01 s cada uno (convierten a .docx vacío, porque son
cifrados; el aviso de cifrado es trabajo del Paquete C).

**El mismo patrón en otros dos sitios**: `parsear_to_unicode` (rango
`beginbfrange`) y `parsear_anchos_cid` (/W forma `c1 c2 w`) usaban
`while c <= fin` con `saturating_add(1)`: con fin == 0xFFFF / 65535
— un rango legal — el contador se quedaba en el máximo y el bucle no
terminaba nunca. Ahora son rangos inclusivos (`..=`). Y de paso: un
CMap ToUnicode sin filtro (sin comprimir) no se leía nunca, porque
`decompressed_content()` de lopdf devuelve Err sin filtro; ahora se
usa el contenido crudo en ese caso. Verificado con 3 PDF sintéticos
hechos a mano: tokenizador con `)` y `{` sueltos ("Hola mundo"
extraído), bfrange `<0000> <FFFF>` (CID 1 → "B") y /W `[0 65535
1000]` (terminan al instante; antes colgaban para siempre).

**Versión del reporte**: el encabezado del CLI decía v0.11; ahora
dice v0.12. El binario release queda en 8.315.008 B (7,93 MiB;
6.766.352 B sin símbolos): +8.992 B sobre la v0.11 sin índice, sin
dependencias nuevas.

**Verificación completa de la ronda**: KillerPDF (310 archivos,
re-corrido entero con `correr-pruebas.py`): 101 limpios / 59 con
avisos / 150 fallan (base v0.10: 100 / 58 / 152), 0 pánicos (era 1) y
0 colgados (eran 2), 5,4 s en total (eran 66,3 s). Los 2 Unicode
pasaron de FALLA a LIMPIO. Nota: un archivo cambió de LIMPIO a AVISOS
(`2501.05722v1.pdf`, tablas 12→5, 7 regiones degradadas a texto) —
efecto del endurecimiento de tablas sin bordes de la v0.11, no de
esta ronda; el texto está intacto (3.316 palabras en el PDF, 3.401 en
el .docx). Corpus py-pdf (41 PDF): 0 .docx inválidos (eran 3) y solo
3 fallos, los mismos 3 errores conocidos de xref/trailer (017, 019,
022); GeoTopo tarda 4,4 s en total (eran 33,7 s); el cifrado 005
sigue saliendo vacío sin aviso (Paquete C). Conejillo de indias (4
tablas/29 filas, 607 palabras del cuerpo, "Mesa de trabajo" con
`pageBreakBefore`): 0 formas y 0 dibujos, sin índice. Reporte de
calificaciones desde el PDF de Word: 128/128 celdas idénticas al Word
original verdadero, Arial, 5 subrayados como `w:u`, 1 página.
Diapositivas (evolucion.pdf): 66 títulos Heading, 2 formas nativas
(las "||", bodyPr ×2), 2 dibujos rasterizados (las llaves), 0 tablas,
0 BFBFBF, 21 `pageBreakBefore`, 11 imágenes, fondo #D9D9C9, sin
índice, 24 páginas en LibreOffice. El lado Word → PDF no se tocó y
sigue en v0.5: el documento de prueba sigue en 7 páginas.

## Alcance de la v0.11 (PDF a Word: Paquete A — invisible, superíndices, anotaciones, cuadros de texto, tablas sin bordes y campo PAGE)

**Prioridad 0 — saneado de XML inválido (bug crítico del corpus)**: el
corpus py-pdf (41 PDF) reveló que el motor escribía en `document.xml`
los códigos de glifo tal cual vienen del PDF, incluidos bytes de
control ilegales en XML 1.0 (0x00–0x1F salvo tab, salto de línea y
retorno): `026-latex-multicolumn` tenía 1 (0x0E, la ligadura `ffi` de
LaTeX en "Official") y `009-pdflatex-geotopo` 1.931. Esos .docx no los
abría ni Word ni LibreOffice. Ahora el escritor (`docx_salida.rs`,
la función que escapa el texto) sanea cada carácter ilegal: lo mapea
a su carácter real según la fuente de la corrida — las fuentes
Computer Modern de TeX no traen ToUnicode y sus códigos bajos son
caracteres reales: texto OT1 (CMR/CMBX/…: griegas mayúsculas 0–10,
ligaduras ff/fi/fl/ffi/ffl 11–15, acentos y dígrafos 16–31), itálica
matemática CMMI (griegas α–χ), símbolos CMSY (− · × ∗ ÷ ± ⊕ ⊆ ≤ ≈
⊂ ≪ …), delimitadores y flechas CMEX (paréntesis, corchetes, ⌊⌋⌈⌉,
↑↓↕⇑⇓⇕) — y para cualquier otra fuente solo las ligaduras
conocidas; lo que no se conoce se elimina. `esc()` sigue siendo la
red de seguridad universal (elimina lo que llegue sin mapear, en
todas las partes del .docx). El informe cuenta los saneados
("Caracteres de control saneados (XML 1.0): N") y avisa. Verificado:
multicolumn 1 y GeoTopo 1.931 contados exactos, 0 bytes ilegales en
todo el XML de ambos .docx, "Official" correcto, δ 56 / ∘ 179 / ⊆
159 / × 85 / ≤ 30 / − 475 / Γ 8 en GeoTopo, y LibreOffice abre los
dos (3 y 739 páginas). Los conteos de palabras de las regresiones no
cambiaron (las ligaduras quedan dentro de su palabra).

**1. Texto invisible (Tr 3) y texto como recorte (Tr 4–7)**: el
intérprete (`pdf_entrada.rs`) descarta los fragmentos con modo de
renderizado 3–7 al extraerlos (Tr 0/1/2, visibles, no se tocan) y los
cuenta; el informe dice "Texto invisible descartado (Tr 3-7): N" y
avisa si una página entera era solo texto invisible. Verificado con
PDF sintético: 4 fragmentos descartados, 2 páginas solo invisibles,
"secreto"/"recorte"/"Solo invisible" ausentes del XML y del texto
extraído.

**2. Superíndices y subíndices**: el intérprete lee el operador `Ts`
(elevación, en puntos: medido con `pdftotext -bbox`, Ts=4 sube el "2"
~4 pt) y guarda el desplazamiento en cada fragmento; además, un
post-pase (`reconstruccion.rs`, `agrupar_lineas`) detecta el
desplazamiento por Tm/Td sin Ts (línea pequeña — ancho ≤0.6× la base
y tamaño ≤0.85× o desplazamiento ≠0 — con |dy| entre 1.5 pt y 0.45×
el tamaño base, sin solape en x; los marcadores de nota al pie se
normalizan antes para no dispararlo). El escritor emite `w:vertAlign`
superscript/subscript con tamaño reducido, como Word. Verificado con
PDF sintético: 2 superíndices y 2 subíndices, `vertAlign` en el XML,
y en el render de LibreOffice el "2" de m² sube ~4.5 pt y el "2" de
H₂O baja ~7.7 pt.

**3. Anotaciones → Word**: el lector (`pdf_entrada.rs`) lee todas
las anotaciones de cada página (Text/Highlight/FreeText/otras, con
/Contents, autor /T, fecha /M o /CreationDate, color /C, /QuadPoints,
color y tamaño de /DA, grosor de /BS o /Border). Los comentarios de
texto van a `comments.xml` (autor, fecha ISO, texto) anclados al
párrafo más cercano (≤60 pt; si no lo hay, aviso); el resaltado se
marca sobre los fragmentos cubiertos por sus quads (>50% del ancho
y contacto con la altura del glifo) como `w:highlight` (color
mapeado al más cercano de los 15 de Word por distancia euclídea); el
texto libre va como cuadro de texto anclado en su posición (tamaño
de /DA o 11 pt, color de /DA o /C, borde de /C con su grosor o
1 pt); las anotaciones sin equivalente (sonido, película, sello sin
texto) solo avisan en el informe. Verificado con PDF sintético: 1
comentario (autor "Vicente", fecha 2026-12-02, texto "Revisa este
párrafo, por favor.", `commentRangeStart` + `commentReference` en
el XML), 1 resaltado (píxel amarillo (255,255,0) detrás del texto en
el render), 1 cuadro de texto (ancla x=400 pt) y 1 aviso por el
Stamp.

**4. Cuadros de texto (`w:txbxContent`)**: `detectar_cuadros_texto`
(`reconstruccion.rs`) busca texto encerrado por un rectángulo de
borde dibujado (≥10×10 pt, <80% de la página, sin otro dibujo
estrictamente dentro, sin imagen centrada dentro, líneas encerradas
de un solo segmento con ≥2 pt de margen y sin compartir base con
líneas fuera del rectángulo — esto protege las celdas de tabla) o por
un relleno (mismas guardas + ancho ≤0.9× el área de texto + ≥3 pt de
margen). Un rectángulo `re f` existe a la vez como dibujo y como
relleno: la rama de relleno marca los dibujos coincidentes como
usados para no duplicarlo como forma. El cuadro se escribe como
`wps:wsp` con `txBox="1"` (con su `<wps:bodyPr/>`, como exige Word),
borde y relleno reales, anclado en su posición y tamaño, con sus
párrafos dentro (listas incluidas). Verificado con PDF sintético: 2
cuadros, tabla intacta (1 tabla, A1/B1/A2/B2), 2 párrafos normales,
borde oscuro y relleno #E6E6FF medidos por píxel en el render.

**5. Tablas sin bordes por alineación**: endurecida en tres puntos
(`region_a_tabla` y `reconstruir_pagina`). (a) Fusión por borde
derecho compartido: una columna de números alineados a la derecha
tiene inicios distintos (150, 5, 1000) pero el mismo borde derecho;
dos columnas distintas casi nunca comparten el borde derecho dentro
de 6 pt: se fusionan los racimos cuyas medianas de borde derecho
difieren ≤6 pt y cuyos inicios distan ≤60 pt. (b) Fusión por solape
de intervalo: el encabezado de una columna, centrado o a la
izquierda, empieza desplazado respecto a los datos ("Importe" a 200
frente a los números a 220–244) pero su intervalo [inicio, fin]
solapa el de su columna (≥8 pt, el de mayor solape); dos columnas
distintas no se solapan. (c) Alineación por columna: una columna
tiene borde derecho consistente (diferencia ≤6 pt) con inicios que
varían >6 pt → `jc=right`; centro consistente → `jc=center`; se mide
solo sobre las filas de datos (el encabezado tiene su propia
alineación y contaminaría la medida) y solo en celdas de una columna.
La asignación de segmentos a racimos es por racimo más cercano
(`racimo_cercano`), no por ventana fija de 6 pt: tras fusionar, el
centro queda lejos de algunos de sus segmentos y la ventana los
perdía. El umbral de ruptura de región bajó de 3 a 2 huecos
(`huecos_ord.len() >= 2`), para que un párrafo suelto tras una tabla
corta no se trague como fila. Verificado con 4 PDF sintéticos: tabla
3×3, tabla con celda vacía y celda de 2 líneas, tabla de 2 filas
con fila "Total" fusionada (gridSpan), y la tabla difícil (números
a la derecha 150/5/1000 en 2 columnas con `jc=right` ×3, título
"CALIFICACIONES" como párrafo aparte, tabla con hueco intacta y los
3 párrafos "Despues..." fuera de las tablas).

**6. Marcadores (outlines) → índice — ELIMINADO por orden del usuario
(2026-12-02, "Quitar el índice siempre")**: el ítem se había
implementado (el lector leía el esquema con `leer_marcadores`, el
reconstrutor generaba la TOC desde los marcadores o, si no los había,
desde los títulos detectados, y el escritor emitía un campo TOC real
con hipervínculos, PAGEREF y estilos TOC1/TOC2). El usuario vio el
índice en evolución y preguntó si venía en el PDF original: no —
evolución no trae /Outlines ni marcadores y el índice de 66 entradas
era inventado a partir de los títulos detectados. Regla: el motor no
inventa contenido que el PDF original no trae. Se eliminó por completo
la generación del índice (`Bloque::Indice`, `EntradaIndice`,
`leer_marcadores`, `recorrer_marcadores`, `pagina_de_destino`, los
marcadores internos `titulo_N`/`marcador_N`, los estilos TOC1/TOC2
y la línea "Índice generado" del informe). Los títulos siguen
llevando sus estilos Heading 1/2, sin marcadores internos.

**7. Números de página como campo PAGE**: el pie repetido del PDF se
resuelve por mayoría (el valor que más páginas traen: prefijo,
sufijo, alineación) y se escribe como campo PAGE real en
`footer1.xml` (prefijo + campo + sufijo, con su `jc`), con
`footerReference` en cada `sectPr` del cuerpo (nunca en el de la
portada, que lleva `titlePg`). El valor en caché es el número de la
primera página que lleva el pie (2 con portada, 1 sin ella). El
informe dice "Número de página del pie: campo PAGE". Verificado con
PDF sintético de 3 páginas: footer1.xml con "Página " + campo PAGE,
`footerReference` en el documento, y en el render de LibreOffice
los pies muestran "Página 1", "Página 2" y "Página 3" (el campo se
actualiza por página).

**Versión del reporte**: el encabezado del CLI decía v0.10; ahora
dice v0.11. El binario release queda en 8.306.016 B (7,92 MiB; 6.760.464 B
sin símbolos): −30.640 B sobre la v0.11 con índice, sin dependencias
nuevas.

**Verificación completa de la ronda**: corpus py-pdf
(026-latex-multicolumn y 009-pdflatex-geotopo): 1 y 1.931 caracteres
saneados, 0 bytes ilegales en todo el XML, LibreOffice abre los dos.
Sintéticos v0.11 (7 PDF): invisible 4/2 páginas, superíndices 2/2,
anotaciones 1/1/1/1, cuadros de texto 2, tablas sin bordes 4 casos,
marcadores 4 entradas, pie con PAGE en 3 páginas. Conejillo de
indias (4 tablas/29 filas, 607 palabras del cuerpo, "Mesa de trabajo"
con `pageBreakBefore`, 5 páginas en LibreOffice): 0 formas y 0 dibujos,
sin índice. Reporte de calificaciones desde
el PDF de Word: 128/128 celdas idénticas al Word original verdadero,
Arial, 5 subrayados como `w:u`, 1 página, sin índice
y sin pie. Diapositivas (evolucion.pdf): 2 formas nativas (las
"||"), 2 dibujos rasterizados (las llaves), 0 tablas, 0 BFBFBF, 21
`pageBreakBefore`, 11 imágenes, fondo #D9D9C9 (píxel (217,217,201)
en la pág. 1), sin índice y 24 páginas en LibreOffice (27 en v0.11
con el índice; 26 en v0.10). El lado Word → PDF no se tocó y sigue en v0.5: el
documento de prueba sigue en 7 páginas.

## Alcance de la v0.10 (PDF a Word: formas nativas — la regla híbrida)

**Formas nativas de Word**: hasta v0.9 todo dibujo de vector salía
como imagen rasterizada y las dos rayitas "||" de la diapositiva de
EVOLUCIÓN PARALELA se perdían del todo (son dos líneas verticales
rectas, sin diagonal, y el filtro antiguo exigía un segmento
diagonal). Ahora cada dibujo se clasifica en `pdf_entrada.rs`
(`clasificar_forma`): **forma nativa** cuando es una figura simple —
una **línea recta** (un solo segmento, o segmentos colineales:
horizontal, vertical o diagonal, con su grosor y color de trazo
reales), un **rectángulo** (trazado cerrado de 4 segmentos rectos en
ángulo recto, con o sin relleno), un **triángulo** (3 segmentos
rectos cerrados) y una **elipse** (4 curvas Bézier cerradas que
encajan en una elipse dentro de una tolerancia del 8%) — y **imagen
rasterizada** (la rasterización v0.9, sin cambios) en todo lo demás:
curvas, llaves, formas libres y trazados de varios segmentos no
simples. Si hay duda, imagen: es siempre el valor seguro. La forma
se emite en `docx_salida.rs` como DrawingML (`wps:wsp` con
`prstGeom` "line" / "rect" / "ellipse", y el triángulo como
`custGeom` con sus tres esquinas exactas en 0..100000 porque el
preset "triangle" es solo el isósceles hacia arriba; la línea lleva
`flipH`/`flipV` según su sentido), con su `a:ln` de grosor y color
reales — o `noFill` cuando el trazado es solo relleno — y su
`solidFill` o `noFill`, dentro de `wp:anchor` con la misma posición
absoluta (relativa a la página) y tamaño que tenía en el PDF, igual
que las imágenes. El reporte anota por separado "Dibujos de
vectores rasterizados a imagen: N" y "Formas nativas de Word: M
(líneas: L, rectángulos: R, triángulos: T, elipses: E)".

**Exclusión por consumo real**: el filtro antiguo (solo trazos con
diagonal) se sustituyó por un filtro de consumo real
(`filtrar_dibujos_consumidos`) que corre sobre todos los trazados de
la página: un trazo NO se vuelve ni forma ni imagen si ya fue
consumido como regla o borde de tabla, subrayado de texto, relleno,
fondo de página o degradado. Las reglas se midieron contra el
simposio: fondo de página completa (≥80% en ambas dimensiones);
rectángulo contenido en un relleno **estrictamente mayor** del mismo
color (el sombreado de un párrafo dentro de una celda de encabezado;
sin lo de "estrictamente mayor" el rectángulo se comía a sí mismo
por su propio relleno); línea horizontal fina: texto encima
(subrayado) o cruza reglas verticales en los dos extremos o abarca
una fila de tabla; línea vertical fina: cadena vertical de trozos
que se tocan a la misma x y cuyos extremos tocan bordes horizontales
(los bordes de tabla del simposio se dibujan en trozos de 4 pt y en
trazos dobles a x=72.0/72.5); rectángulo: un borde prolongado por
una regla que toca su caja (una regla alineada a 300 pt no cuenta).
Verificado: el simposio pasó de 191 dibujos inventados en la primera
pasada a 0, sin tocar sus tablas ni sus subrayados.

**Peculiaridad de LibreOffice: el lado nulo de una línea va con el
grosor, no con 1 EMU**: la primera versión ponía el lado nulo de la
extensión de una línea (ancho 0 en una vertical) a 1 EMU, y
LibreOffice giraba las dos líneas verticales 90° y las dibujaba como
una sola barra horizontal de 126 pt en y=414–416, centrada en el
punto medio de las líneas. Medido con un documento mínimo (variantes
con y sin texto): ancla cx=1 EMU → barra horizontal; ancla
cx=grosor (1.5 pt) → línea vertical en su sitio (x 450–453, y
358–471); la horizontal con cy=1 EMU sí salía bien, así que el
problema es solo el lado nulo vertical. Ahora el lado nulo de la
extensión de una línea es el grosor del trazo en EMU
(`extension_linea`, en los tres sitios: gráfico, ancla y en línea).
En Word no se pudo verificar desde este equipo (no hay Word aquí);
la extensión con el grosor es la correcta según el estándar y es la
que LibreOffice representa bien.

**Límites**: las formas nativas no se ven en Amaranto hasta que la
app tenga soporte de formas (su `BodyReader` marca `Loss.SHAPES`):
eso lo arregla el usuario en la app; el motor sigue emitiendo
`wp:anchor` y no hace el apaño de la imagen en línea. Una tabla de
una sola celda dibujada como un único rectángulo relleno aparecería
también como forma además de como tabla (caso no visto en los
documentos de prueba). Una línea vertical de un diagrama partida en
segmentos colineales cuyos extremos caigan sobre filas de tabla
cercanas podría ser tragada por el filtro de bordes.

**Versión del reporte**: el encabezado del CLI decía v0.9; ahora
dice v0.10. El binario release queda en 7.8 MB (6.3 MB sin símbolos):
+34 KB sobre v0.9, sin dependencias nuevas.

**Verificación completa de la ronda**: diapositivas
(evolucion.pdf, 23 diapositivas 16:9 de PowerPoint): 2 formas
nativas (las dos "||" de EVOLUCIÓN PARALELA, x=451 y x=463, 114 pt
de alto, medidas por píxeles oscuros en el render: columnas en
x≈451.5 y x≈463.5 con hasta 152 px de alto = 114 pt, sin barra
horizontal), 2 dibujos rasterizados (las llaves de las págs. 5 y 7,
anclas 90.0×120.0 pt), 0 tablas, 0 BFBFBF, 21 `pageBreakBefore`, 11
imágenes, 14 archivos de media (11 JPG + 3 PNG, ningún PNG nuevo
para las líneas), 678 palabras, fondo #D9D9C9 en la pág. 1. 26
páginas en LibreOffice (no 24 como en v0.8/v0.9): diagnóstico — al
quitar las 2 formas del documento el render sigue en 26 páginas,
así que las formas no causan las páginas extra; las páginas extra
son derrames de imágenes a página propia (pág. 10 los animales,
pág. 25 los embriones, pág. 26 los esqueletos), comportamiento
preexistente de LibreOffice con este documento; la cifra de 24 de la
v0.9 no se pudo reproducir con la medición actual. Prueba sintética
(PDF hecho a mano, `prueba/generar_formas_v010.py`): diagonal roja,
regla horizontal suelta, rectángulo rojo relleno con borde negro,
rectángulo azul solo relleno (sin borde inventado), triángulo
amarillo y elipse verde como formas nativas; curva Bézier azul como
imagen; la línea bajo "Texto subrayado" como `w:u`, no como forma;
0 tablas. Conejillo de indias (4 tablas de 4, 9, 16 y 5 filas — 29
filas según el motor, 34 `<w:tr>` según python-docx, diferencia
conocida —, 24 BFBFBF reales, 5 páginas en LibreOffice con la
salvedad conocida del derrame de la fila 11:50–12:00, "Mesa de
trabajo" con `pageBreakBefore` en el párrafo 113, enlace de Zoom,
Montserrat, 607 palabras, 0 formas y 0 dibujos); reporte de
calificaciones desde el PDF de Word: 128/128 celdas idénticas al
Word original verdadero, Arial en todos los runs, 5 subrayados como
`w:u`, 1 página, 0 dibujos. El lado Word → PDF no se tocó y sigue
en v0.5: el documento de prueba sigue en 7 páginas.

## Alcance de la v0.9 (PDF a Word: dibujos de vectores rasterizados a imagen)

**Dibujos de vectores como imagen**: las llaves de los diagramas de
las diapositivas se perdían: en el PDF no son texto (no las extrae
`pdftotext`) ni imagen (el motor no las lista), son un solo trazo
curvo dibujado con operadores de trazado (la llave de EVOLUCIÓN
CONVERGENTE es una línea negra de 3 pt formada por 54 segmentos
rectos cortos, caja de 90×120 pt). Ahora el intérprete
(`pdf_entrada.rs`) registra cada trazado pintado como candidato a
dibujo: hace falta al menos un segmento diagonal (las líneas de
tabla, los subrayados y los bordes son horizontales o verticales) y
que no sea un rectángulo solo, así que un trazo ya consumido como
regla, línea fina, relleno o fondo NO se duplica como dibujo. Los
operadores de curva Bézier (`c`, `v`, `y`) se aplanan en 16
segmentos rectos (con la CTM invertida para el punto inicial), y el
nuevo módulo `raster.rs` dibuja el trazado en un PNG con
transparencia a 2× de escala (144 ppp) con su grosor y color reales:
el relleno primero (regla de enrollado distinto de cero) y el trazo
encima, con uniones redondas y 1 px de suavizado. El dibujo llega al
`.docx` como `Bloque::Dibujo` (nuevo): en diapositivas va anclado
(`wp:anchor`, delante del texto) en su posición absoluta de la
página, con un párrafo portador sin espaciado y letra mínima para no
empujar el flujo; en documentos normales va en línea en su lugar de
lectura. El reporte anota "Dibujos de vectores rasterizados a
imagen: N". Verificado: en las diapositivas se rasterizan 2 dibujos
(las llaves de las págs. 5 y 7, nada más) y salen en su sitio exacto
— pág. 5: original x 407–499 / y 328–449 pt, convertido x 408–498 /
y 329–449 pt; pág. 7: original x 389–481 / y 318–438 pt, convertido
x 390–480 / y 317–437 pt; las anclas miden 90.0×120.0 pt exactos y
los PNG son de 180×240 px RGBA. Prueba sintética (PDF hecho a mano
con una media luna en `c` y un triángulo rojo relleno con `f`):
2 dibujos, la curva sale curva, el triángulo sale rojo con borde
negro, y la regla horizontal suelta del mismo PDF NO se convierte
en dibujo.

**Versión del reporte**: el encabezado del CLI decía v0.8; ahora
dice v0.9. El binario release queda en 7.8 MB (6.3 MB sin símbolos):
+35 KB sobre v0.8, sin dependencias nuevas (el rasterizador usa la
biblioteca `png`, que ya era dependencia).

**Límites**: el dibujo ya no es editable: es una imagen de su
trazo, no una forma de Word. Los extremos de línea salen redondos
aunque el PDF diga `butt` (la diferencia es ~1.5 pt en la punta).
Un dibujo anclado va delante del texto (`behindDoc=0`): si en el
PDF un trazo tapaba texto, en el Word también lo tapa. Un dibujo
que solape una tabla se pega encima de ella como imagen.

**Verificación completa de la ronda**: diapositivas
(evolucion.pdf): 24 páginas en LibreOffice, 0 tablas, 0 BFBFBF, 11
imágenes, 2 dibujos rasterizados, fondo #D9D9C9 en la pág. 1
(esquina medida 217,217,201), "origen" entero ×5, 0 "or igen",
671 palabras con todo el contenido (frente a 698 del PDF faltan
solo 27 de numeración de lista: 17 números y 10 viñetas, que Word
genera; los 7 ":" que en v0.8 quedaban como token suelto ahora van
pegados a su palabra como en el PDF); conejillo de indias
(4 tablas de 4, 9, 16 y 5 filas, 24 BFBFBF reales, 5 páginas en
LibreOffice con la salvedad conocida del derrame de la fila
11:50–12:00, "Mesa de trabajo" con `pageBreakBefore`, enlace de
Zoom, Montserrat, 607 palabras); reporte de calificaciones desde
el PDF de Word Y desde el de LibreOffice: 128/128 celdas idénticas
al Word original verdadero, Arial en todos los runs, 5
subrayados, 1 página, 0 dibujos rasterizados (los bordes de tabla
y los subrayados no se convierten en dibujo). El lado Word → PDF
no se tocó y sigue en v0.5: el documento de prueba sigue en
7 páginas.

## Alcance de la v0.8 (PDF a Word: diapositivas — palabras, saltos, sin tablas, fondo de color, sin bordes inventados)

**Palabras partidas**: en `texto_linea` y en `Linea::corridas`
(`reconstruccion.rs`) se metía un espacio entre fragmentos cuando
el hueco pasaba de 0.3 pt. PowerPoint guarda las palabras en
varios pedazos (arreglos TJ con ajustes de espaciado) y el motor
mide cada pedazo con las métricas de la fuente; cualquier error
chico superaba 0.3 pt y partía la palabra ("or igen"). Ahora el
espacio se mete solo cuando el hueco es un espacio real entre
palabras: más de 0.1× el tamaño de fuente. El valor se midió: con
0.2× se unían espacios reales en títulos grandes
("SELECCIÓNNATURAL") y con 0.05× se volvían a partir palabras
("(Evolución Convergente)"). Verificado: "origen" sale entero ×5
en el convertido de las diapositivas, 0 "or igen" / "or i gen"; el
convertido tiene 678 palabras contra 698 del PDF, y la diferencia
son 27 números y viñetas de lista (numeración, no texto) menos 7
":" que quedan como corrida propia con un espacio antes — todas
las palabras de contenido están presentes. El texto del conejillo
de indias y del reporte queda idéntico al de v0.7 (token por
token).

**Saltos de página**: el motor nunca escribía un salto al terminar
una página del PDF; solo ponía `Bloque::SaltoPagina` cuando una
página quedaba con más de 80 pt vacíos abajo y `CambioSeccion`
solo si cambiaba tamaño, orientación o fondo. Por eso 23
diapositivas salían en 28 páginas. Ahora se registra el fin de
cada página del PDF y se emite un salto al final de cada página,
salvo tras la última, tras la portada y cuando la página siguiente
abre sección nueva. El salto se escribe como `pageBreakBefore` en
el primer párrafo de la página siguiente, no como párrafo vacío
con el salto: el párrafo vacío, cuando la página anterior quedó
justo llena, se quedaba solo en una página nueva y dejaba una
página en blanco (en LibreOffice y en Word; medido: 2 páginas en
blanco con párrafos vacíos, 0 con `pageBreakBefore`). Solo si la
página siguiente empieza con una tabla (que no admite
`pageBreakBefore`) se usa el párrafo mínimo de 1 pt. Verificado:
las diapositivas rinden 24 páginas en LibreOffice (eran 28 en
v0.7), con 21 `pageBreakBefore`, 0 párrafos de salto y 0 páginas
en blanco; el reporte sigue en 1 página. La página extra que
falta para 23 es la diapositiva 10: su imagen (378×296 pt) más
título y texto no caben en el área de texto de LibreOffice (la
imagen empieza en y=24 en el PDF, por encima del margen superior
medido de 46.5 pt).

**Páginas tipo diapositiva sin tablas**: `region_a_tabla` rechazaba
regiones sin cuadrícula regular y las cajas de texto de las
diapositivas caían al respaldo de párrafos sueltos (10 regiones
degradadas). Ahora una página se detecta como diapositiva cuando
es apaisada (ancho/alto ≥ 1.6) y trae fondo de página completa: un
rectángulo que cubre la página (de cualquier color, blanco
incluido — PowerPoint dibuja el fondo de la diapositiva como un
rectángulo, y los blancos no se registraban en `rellenos`, así que
la extracción ahora marca `fondo_pagina_completa`) o una imagen de
página completa. En una diapositiva, cada caja de texto sale como
su propio bloque de párrafos en orden de lectura, sin tablas y sin
regiones degradadas. Además las imágenes que se solapan en altura
van lado a lado en un solo párrafo (`Bloque::FilaImagenes`, nuevo),
en vez de apilarse en vertical y desbordar la página, y el tope de
ancho de imagen usa el ancho útil real del documento (antes fijo
468 pt, el de Carta: encogía las imágenes de las diapositivas a la
mitad). Verificado: las diapositivas salen con 0 tablas y 0
regiones degradadas (antes 8 tablas y 10 regiones), 11 imágenes,
las fotos lado a lado en su fila; el conejillo de indias y el
reporte conservan sus tablas.

**Fondo de color sólido como imagen de fondo**: la página 1 de las
diapositivas es un rectángulo sólido de 960×540 de color #D9D9C9
y cada diapositiva trae su propio rectángulo de fondo; el motor lo
veía como un `Relleno` pero su sistema de fondos solo manejaba
imágenes, así que el color se perdía y la página salía blanca.
Ahora, cuando una página tiene un relleno sólido que cubre casi
toda la página (≥80% de ancho y alto), se genera un PNG 1×1 de
ese color exacto y pasa por el pipeline existente de fondos
(encabezado, detrás del texto, por sección para que cada página
conserve su color). No se genera si la página ya tiene fondo de
imagen, si una imagen de página completa tapa el color, si es la
portada o si el color es casi blanco. Las demás imágenes van
encima (en línea, como hasta ahora) y el texto encima de todo. El
reporte anota "Fondos de color sólido: N páginas (#...)".
Verificado: la página 1 del convertido rinde con fondo #D9D9C9
(esquina medida 217,217,201 en el render); las demás diapositivas
son blancas en el PDF (rectángulo blanco de página completa, sin
fondo inventado); el conejillo de indias no cambia (su portada ya
es imagen de fondo, sin duplicar) y el reporte sigue con página
blanca.

**Bordes grises inventados**: las tablas de las diapositivas
llevaban bordes explícitos `single sz=4 color=BFBFBF` en todas
las celdas aunque el PDF no dibujó ningún recuadro: bastaba
cualquier línea dibujada en la región para que TODA la tabla
llevase bordes (`con_bordes = limites_unicos.len() >= 2 ||
!xs_borde_unicos.is_empty()`). Ahora la tabla solo lleva bordes
cuando el PDF realmente dibujó bordes alrededor de sus celdas: se
exige cuadrícula real (≥2 límites de fila) Y al menos 2 bordes
verticales cuyas reglas cubran ≥50% de la altura de la tabla; si
se detectó por alineación, se escribe con bordes `none` (el camino
que ya existía). Verificado: 0 BFBFBF en el convertido de las
diapositivas (antes 8 tablas con bordes grises y el texto de
"EVOLUCIÓN PARALELA" troceado en cajitas); el simposio conserva
sus 24 BFBFBF (6 por tabla, bordes reales) y el reporte conserva
los 6 de su tabla principal y 0 en la de firmas.

**Nota honesta sobre la paginación en LibreOffice**: las
diapositivas quedan en 24 páginas (no 23) y el simposio en 5 (no
4). En el simposio la fila 11:50–12:00 se derrama sola a la pág.
3 porque LibreOffice añade ~0.5 pt por fila por los bordes de
tabla (ya documentado en v0.7); el relleno medido (7.28 pt) es el
correcto en Word, la estructura del documento tiene los saltos en
su sitio (sección tras la portada, salto antes de la tabla de las
12:05 y `pageBreakBefore` en "Mesa de trabajo", que abre la pág.
4 en la estructura) y en Word la tabla cabe exacta. En las
diapositivas la página extra es la 10 (imagen + título + texto no
caben en el área de texto de LibreOffice). Nota de entorno: en
este equipo ya está instalada Carlito (`fonts-crosextra-carlito`),
la gemela métrica de Calibri, así que los renders de LibreOffice
ya usan las métricas correctas de Calibri (antes caía en
Liberation Sans, más ancha, y eso derramaba una línea en dos
diapositivas).

**Versión del reporte**: el encabezado del CLI decía v0.7; ahora
dice v0.8. El binario release queda en 7.7 MB (6.3 MB sin
símbolos).

**Verificación completa de la ronda**: diapositivas
(evolucion.pdf, 23 diapositivas 16:9 de PowerPoint): 24 páginas en
LibreOffice, 0 tablas, 0 regiones degradadas, 11 imágenes, fondo
#D9D9C9 en la pág. 1, 678 palabras con todo el contenido, 2
páginas solo-imagen, 1 hipervínculo, 27 ítems de lista; conejillo
de indias (4 tablas/29 filas, 5 páginas en LibreOffice con la
salvedad del derrame de la fila 11:50–12:00 por LibreOffice,
"Mesa de trabajo" con `pageBreakBefore`, enlace de Zoom,
Montserrat, 607 palabras idénticas a v0.7 token por token);
reporte de calificaciones desde el PDF de Word Y desde el de
LibreOffice: 128/128 celdas idénticas al Word original verdadero,
márgenes 42.5/36 (43.0 arriba/abajo en el PDF de Word), Arial en
todos los runs, 5 subrayados, 1 página. El lado Word → PDF no se
tocó y sigue en v0.5.

## Alcance de la v0.5 (Word a PDF: fuentes de estilo, subrayado, lvlOverride y primera línea)

**Fuente del estilo en el PDF**: el motor leía styles.xml pero
escribía todo con la fuente por defecto. Ahora hay un registro de
fuentes (`fuentes.rs`): escanea el directorio dado y los del
sistema (Liberation, DejaVu, `~/.fonts`), agrupa por familia con
sus 4 variantes y resuelve cada nombre con una cadena de respaldo
(Arial/Helvetica → Liberation Sans, Times New Roman → Liberation
Serif, Courier New → Liberation Mono, Calibri → Carlito si está y
si no Liberation Sans, Cambria → Caladea si está y si no
Liberation Serif, Montserrat → Montserrat; lo desconocido va a la
familia por defecto y se avisa una vez por nombre). El PDF
incrusta bajo demanda solo las variantes que de verdad se usan, no
todas las familias. La fuente del estilo (Normal, Título 1/2,
herencia) llega al PDF y el formato directo manda sobre ella.
Verificado: en el documento de prueba el cuerpo sale en
Liberation Serif (Normal), el Título 1 en Liberation Sans y el
Título 2 en Liberation Mono, visibles en el render; el run en
Times New Roman sale en serif y el run en "FuenteQueNoExiste" sale
en la fuente de respaldo con el aviso "fuente 'FuenteQueNoExiste'
no instalada, se usa Liberation Sans en su lugar". Nota honesta:
Calibri y Cambria caen en Liberation Sans/Serif porque Carlito y
Caladea no están instaladas en este equipo; las métricas difieren
un poco de las de Word.

**Subrayado**: los runs con `w:u` no dibujaban nada. Ahora el
diseño marca cada palabra subrayada y el PDF dibuja la línea bajo
el texto: grupos de palabras subrayadas seguidas con el mismo
color comparten una sola línea de punta a punta (el hueco entre
palabras del mismo run también queda subrayado, como en Word),
con la posición y el grosor de las métricas de la fuente
(`underline_metrics`) y el color del run. Verificado: runs
subrayados simples y un título subrayado, con la línea continua
incluso al partirse entre dos renglones.

**lvlOverride**: la numeración con `lvlOverride` se ignoraba
entera (solo sobrevivía el `startOverride`): en
`numeracion.rs` el nivel se tomaba dentro de la tupla del primer
`if let` y, si el patrón fallaba (nivel sustituto, sin abstracto
activo), el `take()` ya lo había consumido. Ahora el nivel se toma
una vez en una variable y luego se decide si va al abstracto o al
sustituto. Verificado con una lista decimal "%1." cuyo num cambia
el nivel 0 a lowerLetter "%1)" empezando en 3: las etiquetas
salen c), d) y e).

**Sangría de primera línea**: los párrafos con `w:ind firstLine`
no se sangraban. Ahora el diseño recorta el primer renglón
(ancho útil menos la sangría, y empieza más a la derecha) y el
valor llega desde styles.xml y document.xml. Verificado:
`pdftotext -bbox` mide la primera línea 36.0 pt a la derecha de
las demás (0.5 pulg, el valor del documento) y el párrafo de
control sin sangría empieza en el margen.

**Verificación completa de la ronda**: documento de prueba nuevo
(`prueba/generar_prueba_v05.py` → `prueba-v05.docx`, 1 página):
fuentes de estilo visibles (Serif/Sans/Mono), subrayado simple y
de título, lista c)/d)/e), sangría 36.0 pt exactos, aviso de
fuente desconocida; regresión del documento de prueba existente:
sigue en 7 páginas con formas, notas al pie y listas intactas;
prueba de humo PDF → Word con el conejillo de indias: 4
tablas/29 filas, 4 páginas, pág. 2 cortando en 11:50–12:00 y
"Mesa de trabajo" abriendo la pág. 4. El lado PDF → Word no se
tocó y sigue en v0.8.

## Después

1. Compilar para Android (NDK) y el puente JNI con la app.
2. Nwish OCR (proyecto aparte, después de terminar el motor):
   leer el texto de los PDFs escaneados.

## v0.48 (2026-12-06)

Estado actual: versión 0.48.0. Pies sobre azul en blanco con panel completo
(Fig 15.4: pie blanco sobre azul, panel de ~180 pt; Fig 47.3: pie blanco
completo, «2dF.» visible); pie 23.5 con su 1ª línea completa; primaria
deduplicada (2.148 frente a 2.150: los cuadros «CAMPOS FORMATIVOS»
duplicados caen de 18 a 6) y oscurecida («PROMEDIO FINAL DE GRADO» y FOLIO
ya se leen en negro); VERA con ojos con condición global de dy (evolución
8 → 3, padrón 12 → 8); pruebas para WD (+27 funciones, 0 de producción);
portada en diseño cerrado, sin código (0 líneas, decisión de capacidad).
Corrección de premisa: el panel de la contraportada es gris #D8D7D7 en el
original, no blanco (color ICC sin perfil; la corrección real es un motor
ICC). Puertas: Cosmos 31 tablas reales, 291/291 imágenes, 99,33% de
palabras; padrón 740/740 tablas en 740 páginas LO; corpus KillerPDF
92/150/68 y py-pdf 15/26/0; pruebas 508 lib + 11 bin, 0 fallos. Queda:
diagnosticar por qué la regla W5 del padrón no se dispara (firmas pegadas
en p. 740); tabla estelar sin integrar; portada posicional (mecanismo W3).

## v0.47 (2026-12-06)

Estado actual: versión 0.47.0. Ancla dy de fondos corregida (re-ancla al pie:
Fig 47.3 y Fig 15.4 ya no tapan texto); tabla estelar legible sin solape;
portada con su bloque dentro del panel gris (título x=153,9 pt); primaria
30 → 36 tablas (246 filas reales) con la causa medida (dos exportaciones
de Illustrator 24.2); umbrales de VERA con ojos afinados (negro macizo >1%,
tinta 8%, partidos con doble condición); helper compartido degradado+relleno
(neto −28 líneas). Puertas: Cosmos 31 tablas reales, 291/291 imágenes,
99,33% de palabras; padrón 740/740 tablas en 740 páginas LO; corpus
KillerPDF 92/150/68 y py-pdf 15/26/0; pruebas 454 lib + 11 bin, 0 fallos.

## v0.46 (2026-12-05)

Estado actual: versión 0.46.0. Modos «Fiel al PDF» y «Editable limpio»
(`--modo fiel|limpio`); VERA (Verificación Estructural por Referencia y Ajuste) con
`--vera-ojos` opcional (corre VERA con ojos al final de la conversión). Puertas:
Cosmos 31 tablas reales (la puerta «40» contaba 9 falsas y se retiró), 291/291
imágenes, 99,33% de palabras; padrón 740/740 tablas en 740 páginas LO; corpus
KillerPDF 92/150/68 y py-pdf 15/26/0.

Pruebas: `cargo test --release`. Los tests que leen el Cosmos usan la variable de
entorno `NWISH_COSMOS_PDF` (ruta al PDF de prueba); si no está puesta o el archivo
no existe, esos tests se saltan en vez de fallar. Sin ella, el resto de la suite
corre igual.
