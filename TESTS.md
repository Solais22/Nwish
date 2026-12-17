# TESTS.md — Resultados de pruebas, v0.97 (anonimizados)

Análisis de pruebas de Nwish **v0.97.0** (2026-12-17), variante pública
(sin Nwish OCR: el OCR es una pieza privada aparte y no forma parte de
este repositorio). Los documentos de control se nombran con etiquetas
genéricas; ningún documento de prueba se nombra en este archivo ni en
los nombres de archivo del árbol.

> **Nota v0.87–v0.97 (auditoría externa cerrada):** diez puntos
> verificados afirmación a afirmación y corregidos un punto por
> versión, medidos en los seis documentos de control en cada paso:
> artefactos con clase y conteo (v0.87), contraste tras quitar fondos
> (v0.88), cifrado E006 sin adivinar claves ni Word vacío (v0.89),
> saltillo entrelazado y bidi con `w:rtl` (v0.90), denominador
> independiente por censo del original (v0.91), tablas con bordes
> medidos/`vMerge`/`gridSpan` (v0.92), justificado por bordes
> alineados (v0.93), radio/girado/huecos/marcador medido (v0.94),
> higiene y cota de memoria (v0.95), corpus de regresión ejecutable
> con 38 fixtures sintéticos y manifiesto (v0.96; revertir una regla
> hace fallar el corpus, comprobado) y refactor de las cuatro
> funciones gigantes con `document.xml` idéntico byte a byte en los
> seis documentos (v0.97). Medición final (fiel, WordCraft; diagrama
> también LibreOffice): diagrama 8 → 8 páginas, 300/302 palabras en
> su sitio (99,3 %, LibreOffice); científico 32 → 37 páginas (límite
> declarado), presentes 94,5 %, 46 tablas, orden 71,4 %; ejemplo
> 3 → 3, informe 5 → 5, catálogo 5 → 5, artículo 3 → 3. Suite
> pública en frío desde el zip: 814 + 12 + 2 + 11 + 9 del corpus,
> 0 fallos (1 ignorada: bomba de 3.000.000 de operadores). Residuales
> declarados: paginación del científico 32 → 37, funciones grandes
> restantes (500–935 líneas) y confirmación en Word real pendiente.
>
> **Nota v0.64–v0.72** (primera publicación desde la v0.63.0): VERA hace
> 3 comprobaciones por conversión con reacomodo entre rondas (v0.64);
> mide capas y relaciones y el motor pasa los fondos detrás del texto
> y ata etiquetas a su figura (v0.65); polilíneas, curvas, conectores
> y formas giradas salen como formas nativas, con métrica de trazos
> nativos contra rasterizados en cada reporte (v0.66); el verificador
> de palabras se corrigió (v0.67); la contención del documento de
> prueba llegó a 0 (v0.68); la deriva de paginación se atacó en su
> causa (v0.69); autores como párrafos centrados y referencias dentro
> de las columnas (v0.70); sello lateral girado en su margen (v0.71);
> en los diagramas, cada texto vive dentro de su figura (v0.72).
> Documento de prueba de 32 páginas: huecos verticales 29 → 5,
> contención 8 → 0, contenido 99,7 %, imágenes 154/154, 45 tablas,
> trazos nativos 505/524, 43 páginas en el render de prueba. Suite
> pública en frío: 723 + 11 + 2 + 11, 0 fallos. Las tablas históricas
> de abajo son las de la v0.63 publicada.
>
> **Nota v0.73–v0.75:** arcos verdaderos en cápsulas y rectángulo de
> texto de forma corregido (v0.73); verificación renderizada con
> desviaciones visibles contadas, reinterpretación semántica de VERA
> y formas predefinidas de Word (v0.74: en el documento de diagrama,
> tablas inventadas 11 → 0, palabras en página distinta 23 → 0,
> desviaciones visibles 36 → 20); unidad de diagrama por contención,
> correspondencia de páginas e índice de marcadores heredado (v0.75:
> desviaciones visibles 20 → 12, formas con texto 187 → 194, todo el
> texto real editable). Documento científico de prueba (32 páginas):
> 13.623/13.799 palabras, 45 tablas, trazos nativos 505/524, índice
> heredado de 24 entradas, paginación 43 páginas en el render de
> prueba (límite declarado). Suite pública en frío desde el zip:
> 745 + 12 + 2 + 11, 0 fallos.
>
> **Nota v0.76:** orden XML de formas con texto corregido según el
> esquema de Word con validador automático del orden de hijos en cada
> parte emitida; espaciado cero en formas; capas por orden de dibujo;
> objetos de diagrama anclados a la página; racimo denso de cápsulas
> como una forma editable por cápsula; línea de título única; punteado
> del PDF como punteado de Word; verificación renderizada por defecto
> y similitud baja como aviso declarado. Documento de diagrama de
> prueba: desviaciones visibles 12 → 0, formas con texto 194 → 230,
> trazos nativos 217 → 257 con 0 imágenes. Documento científico de
> prueba: 13.623/13.799 palabras, 45 tablas, trazos nativos 562
> frente a 18 rasterizados, paginación 43 páginas en el render de
> prueba (límite declarado). Suite pública en frío desde el zip:
> 747 + 12 + 2 + 11, 0 fallos.

> **Nota v0.77–v0.78:** cabecera y título en su sitio, rótulos de
> diagrama anclados dentro del modelo, punteadas de segmentos como
> punteado de Word, lista que reinicia y VERA contando palabras fuera
> de sitio (v0.77: documento de diagrama, palabras en su sitio
> 259 → 300 de 302, vara LibreOffice); tablas con filas altas y
> relleno de celda sin cortarse fila a fila, texto claro sobre panel,
> cadenas de sub/superíndices enteras, dos columnas sin partir en
> cada párrafo y autodiagnóstico honesto con similitud topada si algo
> se degrada (v0.78: tres documentos generales de prueba en las
> páginas exactas del original con sus tablas recuperadas; documento
> científico de 32 páginas: 13.623/13.799 palabras, 44 tablas,
> paginación 43 páginas en el render de prueba, límite declarado).
> Suite pública en frío desde el zip: 751 + 12 + 2 + 11, 0 fallos.

> **Nota v0.79–v0.86:** la evidencia auxiliar ya no crea tablas
> falsas y el ejemplo visual vuelve a 3 páginas (v0.79); el hueco
> de figura se paga una vez, científico 42 → 38 páginas (v0.80); el
> encabezado repetido no marca el margen (v0.81: informe de prueba,
> palabras en su sitio 25 → 183); columnas escalonadas por bandas,
> científico 38 → 37 páginas (v0.82); hueco anterior de forma
> anclada pagado (v0.83); hueco entre piezas en línea pagado una
> vez, sangría y justificado medidos (v0.84); palabras pegadas tras
> etiqueta separadas, presentes del científico 91,2 → 94,4 % y
> orden 68,1 → 72,8 % (v0.85); panel alto con alto exacto, paso
> medido dentro de forma y serif LaTeX con gemela métrica (v0.86).
> Documento de diagrama de prueba intacto: 300 de 302 palabras en
> su sitio (vara LibreOffice). Científico: 37 páginas en el render
> de prueba frente a 32 del PDF, límite declarado. Suite pública
> en frío desde el zip: 765 + 12 + 2 + 11, 0 fallos.

## Suite unitaria

```sh
cargo test --release
```

**694 pruebas de biblioteca + 11 + 2 + 11 del binario, 0 fallos**, medido en el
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
| Muestra de 310 PDFs | 93 | 147 | 70 |
| Colección pequeña de 41 PDFs | 19 | 22 | 0 |

La variante pública v0.63 no se volvió a medir sobre el corpus: en PDFs
con capa de texto se comporta como la variante con OCR (mismo código,
sin OCR); las páginas escaneadas salen como imagen, sin texto editable.
Tres archivos cambian de clase entre v0.61 y v0.62 (medido en la variante con OCR:
92/149/69 → 93/145/72 y 16/25/0 → 19/22/0; una mejora neta en la muestra
grande — un archivo pasa de AVISOS a LIMPIO — y tres mejoras netas en la
colección pequeña, sin empeoramientos; los tres archivos que pasan de
AVISOS a FALLA en la muestra grande son tiempos de pared a 60 s por
inanición de CPU durante la corrida — su tiempo de CPU bajó — y
re-ejecutados en solitario convierten con avisos; verificado no
regresión en los tres casos).
La puerta que manda es que
ninguna corrección mejore un documento y empeore otro: cada arreglo se
mide en los documentos de control y se rechaza si regresa alguno.

## Documentos de control (v0.63)

| Documento | Palabras | Tablas | Imágenes | Páginas (LibreOffice) |
|---|---|---|---|---|
| Libro de prueba A (230 pp) | 57.583 (conteo directo en el .docx) | **32** | 291 / 291 | 254 (242 en WordCraft) |
| Registro de prueba (740 pp) | 150.993 de cuerpo + encabezado corrido en su header | **741** | 3 / 3 | **740 exactas** |
| Boleta de prueba (12 pp) | 2.150 / 1.992 (motor), 2.112 (docx) | **36** | 33 / 33 | 15 |
| Documento de prueba D | 680 / 698 | 0 | 14 / 14 | 23 |
| Documento de Chromium (14 pp) | 6.170 | 34 | 141 | 16 |
| Documento de referencia (32 pp) | cobertura real **99,7 %** | 46 | 154 / 154 | 52 (44 en WordCraft) |

En el documento de referencia, VERA reporta 8 desviaciones de
contención (paneles de ejemplo del apéndice) y 29 de huecos verticales
de 76 comparados, declaradas como límites; la correspondencia exacta
de páginas (32 del PDF frente a 44/52 del convertido) es un límite
medido, no una regresión. En el registro de prueba, el encabezado
corrido de cada página vive en el header de Word desde la v0.63 (antes
se repetía como párrafos de cuerpo 740 veces).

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
- **Puerta de tablas**: **32 tablas reales**. La puerta anterior («40
  tablas») se retiró porque contaba 9 tablas falsas (prosa detectada
  como tabla). En la v0.61 la puerta bajó de 33 a 32: dos fragmentos del
  mismo bloque se fusionaron en una sola tabla cada uno (R16b). En la
  v0.51 la puerta subió de 31 a 33: las 2 nuevas son reales (dos grupos
  de figuras del libro de prueba A, verificadas en el PDF original:
  antes salían como texto y ahora salen como tabla).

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

- **Nuevo en la v0.62**: las etiquetas de texto de una figura
  vectorial agrupada salen como cajas de texto ancladas sobre su
  figura, no como párrafos sueltos en el flujo (R23; en el documento
  de referencia los cuadros de texto pasan de 100 a 164 y las anclas
  de 602 a 666, con VERA contención de 52 a 29; un defecto real de R23
  — los fragmentos de una etiqueta se pegaban sin espacio — se
  corrigió en R23b); un encabezado numerado que comparte renglón con
  su cuerpo se parte por el cambio de tamaño y sale en párrafo propio
  con Heading y el número como texto literal (R24; el «4. …» de 12 pt
  ya no se funde; los 10 encabezados de sección pasan de numPr a
  número literal y el conteo de palabras sube en 10); una sola línea
  con varios segmentos ya no es una región de tabla y vuelve a texto
  (R25; las regiones degradadas del documento de referencia bajan de
  46 a 6, y las 6 restantes son cúmulos de rótulos correctamente
  degradados); y una imagen de muestras crudas con máscara de
  suavizado compone su máscara sobre blanco como las de filtro
  terminal (R27; los avisos SMask del documento de referencia bajan
  de 15 a 0). El demo no cambia respecto a la v0.61 (document.xml
  idéntico): ninguna de estas reglas toca ese documento. VERA compara
  28 elementos con 0 desviaciones de hueco en el ejemplo. El corpus
  queda en 93/145/72 y 19/22/0 (ver arriba).

## Cifrado

PDF protegidos con **AES-256** (revisiones 5 y 6) y RC4 se abren con la
contraseña. Sin contraseña, o con una incorrecta, la conversión se niega
con el error **E006** y el código de salida no es 0.

## Límites conocidos (v0.62, variante pública)

- Las páginas escaneadas sin capa de texto salen como imagen, sin
  texto editable: la variante pública no incluye Nwish OCR (pieza
  privada aparte).
- En PDFs de Chromium/Skia con texto glifo por glifo, la v0.62 deja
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
  la v0.54). En la v0.62 el demo no cambia respecto a la v0.61
  (document.xml idéntico). La similitud visual que reporta el motor baja a 63,3%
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
  referencia quedan 29 (R23 ancló las etiquetas de figuras
  vectoriales sobre su gráfico: quedan rótulos de barras y artefactos
  del apéndice) como límites declarados.
- El color de un panel gris de la portada del libro de prueba A sale
  #C9CCCE en vez del gris #D8D7D7 medido (R31: 89.759 px en Poppler,
  desviación Δ(15,11,9)): el gris vive en un perfil ICC CMYK que el
  motor convierte por su alternativa sin aplicar el perfil. Aplicar el
  perfil exige un motor ICC (cientos de líneas, fuera de presupuesto);
  un arreglo estrecho para este gris sería un parche para un documento.
  Declarado límite (R31).
- Las etiquetas de las figuras vectoriales agrupadas ya se anclan sobre
  su figura cuando caen dentro de su caja (R23, dibujo de al menos
  80×40 pt); las que caen fuera de la caja, o en dibujos pequeños,
  siguen como párrafos sueltos junto a su figura (residual de R23, no
  del límite R14a, que queda cerrado para el caso medido).
- La caja de texto canónica sigue pendiente de confirmación en Word
  real (teléfono): su causa en Word no está establecida de primera mano.
- La regla horizontal del encabezado no se reproduce en ningún
  documento de control (R29: barrido de 11 documentos; ningún
  encabezado corrido con regla emitida como líneas sueltas). Sin caso
  no hay regla general que escribir; se declara sin código. Hallazgo
  adyacente medido (registro de prueba, no es la regla R29): su
  encabezado repetido queda 740 veces como párrafos del cuerpo porque
  su posición queda fuera de la zona de encabezado (60 pt); ampliar
  la zona es otra regla con riesgo en todos los controles y queda como
  defecto medido para priorizar.
- La correspondencia «una página del PDF = una página de Word» del
  modo fiel queda declarada límite (R28): el documento de referencia
  sale en 44 páginas en WordCraft y 52 en LibreOffice frente a 32 del
  PDF, con 0 saltos de página explícitos; la deriva medida por anclas
  llega a +12. Forzar un salto por página ya se midió en la v0.55 y
  cuesta +7 páginas en el documento de Chromium; cerrar el 32→44
  exacto exigiría igualar la altura de cada bloque con la del PDF,
  fuera de presupuesto.
- El margen derecho ya se mide y aplica desde la v0.31 (R30): sección
  principal frente a margen derecho del PDF en la página 1 — libro A
  50 frente a 54 pt, registro 36 frente a 30, boleta 22 frente a 20,
  Chromium 36 frente a 37, documento de referencia 58 frente a 58
  (exacto); todas dentro de ±6 pt. El margen varía por página en el
  propio PDF, así que ningún margen único por sección puede ser «el»
  margen derecho de cada página: es un límite del modelo de secciones
  de Word, no un defecto del motor.
