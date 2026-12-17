# COMO-FUNCIONA.md — Cómo funciona Nwish (v0.97)

Nwish es el motor de conversión de Amaranto. Este documento explica qué es,
cómo funciona por dentro, por qué se hizo así y qué lo hace distinto. Está
escrito para quien abre el repositorio y quiere entender el motor sin leer
102.723 líneas de código: cada afirmación se puede comprobar en el árbol
(`src/`, `Cargo.toml`) y los números de pruebas están en `TESTS.md`.

> **Versión del documento:** actualizada a la v0.97 (2026-12-17; la release
> publicada más reciente es la v0.97.0). Desde la v0.86 se cerró una
> auditoría externa de diez puntos, un punto por versión: artefactos
> `/Artifact` con pila, clase y conteo (v0.87); contraste re-comprobado
> tras quitar fondos en modo limpio (v0.88); cifrado sin adivinar
> claves, E006 real sin escribir Word vacío (v0.89); glifo de respaldo
> entrelazado y bidi intra-fragmento con `w:rtl` (v0.90); denominador
> independiente del verificador por censo del original (v0.91); tablas
> con bordes medidos, `vMerge` de una línea y `gridSpan` desde la
> rejilla dibujada (v0.92); justificado por bordes alineados (v0.93);
> radio redondeado, girado en el cuerpo, hueco antes de forma en línea
> y marcador de lista medido (v0.94); higiene (LICENSE,
> `rust-version = "1.92"`, pruebas sin rutas fijas) y cota global de
> memoria contra bombas de operadores (v0.95); corpus de regresión
> ejecutable (v0.96) y refactor de las cuatro funciones gigantes sin
> cambio de comportamiento (v0.97). Las secciones de arquitectura y
> librerías describen el motor tal como nació y siguen vigentes; el paso de
> VERA y los límites están al día. Cuando el motor cambia, este documento
> se actualiza con él.
>
> **Diagrama de flujo animado:** [demo/diagrama-flujo.html](demo/diagrama-flujo.html) —
> el recorrido completo del motor (leer → extraer → reconstruir → escribir →
> verificar → Word), con sus ramas (cifrado, escaneado, CMYK). La tarjeta de
> datos del diagrama es de la v0.39; el flujo sigue vigente.

---

## 1. ¿Qué es Nwish?

**Nwish es un motor offline, escrito en Rust, que convierte documentos entre
PDF y Word.**

- **PDF → Word:** lee un PDF y escribe un `.docx` real (un ZIP con XML de
  Word), con el texto como texto editable, las tablas como tablas de Word,
  las imágenes como imágenes y la estructura del documento reconstruida.
- **Word → PDF:** lee un `.docx`, lo diseña (corta los párrafos en renglones,
  pagina, coloca tablas e imágenes) y escribe un PDF.

No necesita internet, no llama a ningún servicio y no depende de Microsoft
Word ni de LibreOffice para convertir: todo el trabajo lo hace el propio
motor. Es una sola librería (`nwish`) con dos binarios: `nwish` (la
herramienta de conversión) y `vera-ojos` (verificación visual, aparte).

```
nwish entrada.docx salida.pdf
nwish pdf-a-word entrada.pdf salida.docx [--modo fiel|limpio] [--password <contraseña>] [--log archivo.log] [--vera-ojos]
```

Códigos de salida (PDF a Word): **0** = convertido sin avisos, **1** = PDF
corrupto o no convertible (o error de lectura/escritura), **2** = convertido
con avisos (hay que revisar el reporte), **3** = uso incorrecto. Word a PDF
sale 0 o 1.

Cada conversión devuelve además un **reporte**: cuántas páginas, párrafos,
títulos y tablas se convirtieron, y qué se degradó o se avisó. Si algo no se
puede convertir tal cual (un vídeo, una forma compleja), el motor no lo
inventa ni lo esconde: lo deja como imagen si la hay, o avisa.

---

## 2. ¿Por qué Rust? ¿Por qué un motor propio desde cero?

### ¿Por qué Rust?

- **Velocidad con control:** Rust compila a código nativo y no tiene
  recolector de basura: el motor convierte un libro entero en segundos y
  la memoria está bajo control. La filosofía del proyecto es gastar esa
  velocidad en fidelidad, no en ir más rápido: si un doble pase de
  verificación hace la salida más fiel, se hace.
- **Seguridad sin pagarla en rendimiento:** el compilador impide clases
  enteras de errores (punteros nulos, carreras de datos) antes de
  ejecutar. El árbol no tiene ni un solo bloque `unsafe`.
- **Un solo binario, sin runtime:** el motor se distribuye como un
  ejecutable, sin intérprete ni dependencias del sistema que instalar.
  Eso importa porque va dentro de una app (Amaranto) que debe funcionar
  offline en un teléfono.

### ¿Por qué propio, en vez de usar un SDK comercial o copiar otro motor?

Porque la decisión del proyecto es **tener el motor, no alquilarlo**:

- Un SDK comercial de pago se alquila: si cambia el precio, la licencia o
  el proveedor, el proyecto queda atado. Nwish no depende de nadie.
- Copiar el código de otro convertidor sería copiar su camino, con sus
  errores y sus límites. La regla que se sigue es la del resultado: el
  resultado no tiene dueño (2 + 2 = 4 para todos), pero el camino sí. Se
  estudia cómo resuelven otros motores un problema, se entiende el
  resultado que consiguen y se inventa un camino propio, mejor si se
  puede. **Mejorar la rueda, no reinventarla.**
- Hacerlo desde cero es lo que permite que cada regla del motor sea una
  regla general, medida y explicada (ver §6), en vez de una caja negra.

---

## 3. Arquitectura: el pipeline en pasos

Un PDF no trae párrafos, ni tablas, ni títulos: trae caracteres sueltos con
una posición, imágenes y trazos de dibujo. Un `.docx` sí trae párrafos,
estilos, tablas y secciones. Convertir es reconstruir lo segundo a partir de
lo primero, y eso se hace en tres pasos.

### Paso 1 — Convertir (extraer del PDF)

`src/pdf_entrada*.rs` lee el PDF y extrae **fragmentos**: cada fragmento es
un trozo de texto con su posición (x, y), tamaño, fuente, color y negrita o
cursiva, más las imágenes, los trazos de dibujo, las reglas (líneas) y los
formularios. Para eso el motor tiene su propio intérprete de los
*content streams* del PDF (los programas que describen cada página):
interpreta los operadores de texto (`Tj`, `TJ`…), resuelve las fuentes
(incluida la tabla `ToUnicode`, que dice qué carácter es cada glifo), mide
los anchos de los glifos y descodifica las imágenes.

También repara PDFs dañados (`src/pdf_reparacion.rs`: cabecera, tabla xref y
tráiler) y descifra los protegidos (ver §5).

### Paso 2 — Reconstruir (el Word en su primera versión)

`src/reconstruccion*.rs` toma los fragmentos y decide qué son: agrupa los
fragmentos en líneas, las líneas en párrafos, detecta títulos por tamaño,
detecta tablas, listas, figuras, columnas y notas al pie. El resultado es
un modelo lógico de documento (`src/documento_logico.rs`), independiente de
Word. Después `src/docx_salida.rs` escribe ese modelo como `.docx` real
(ZIP + XML de Word: `document.xml`, `styles.xml`, `numbering.xml`,
`footnotes.xml`, encabezados y pies).

El orden importa: primero el contenido, y la organización al final. La
reconstrucción no decide la paginación de Word: escribe la estructura y
deja que Word pagines; lo que sí fija son anclas, secciones, sangrías y
espaciados declarados.

### Paso 3 — Comparar y ajustar (VERA)

`src/vera.rs` es el tercer paso. VERA son las siglas de **Verificación
Estructural por Referencia y Ajuste**. El motor pone el Word que acaba de
escribir encima del PDF original, como una hoja transparente, y compara
elemento por elemento: cada elemento tiene un valor —color, posición,
tamaño, acomodo— en la capa PDF y en la capa Word. Si un elemento está en
un sitio en el PDF y en otro en el Word, el motor lo mueve para que queden
lo más parecidos posible. Desde la v0.64 el bucle es de **tres
comprobaciones con reacomodo del motor entre ellas**: VERA analiza y
comunica las desviaciones, el motor reacomoda, VERA hace un segundo
análisis, el motor corrige, VERA hace el análisis final y el motor da el
último ajuste. Cada ronda se resume en una métrica de desviación; si una
ronda empeora la medición siguiente, se revierte y se entrega el mejor
estado medido (guarda de convergencia). El `.docx` que se entrega ya es
el ajustado. La serie paso a paso con una hoja real está en el
[README](README.md#el-proceso-paso-a-paso-con-una-hoja-real).

Cómo funciona VERA, con honestidad:

- **Compara geometría declarada, no píxeles.** Lee el `.docx` que escribió
  (del ZIP) y compara números: posiciones y tamaños declarados. No pinta
  nada. Por eso la prueba decisiva sigue siendo abrir el `.docx` en
  Microsoft Word real: Word puede mover el texto fluido al paginar, y eso
  no lo ve la geometría declarada.
- **Empareja por posición + tamaño + color juntos.** Si hay ambigüedad (dos
  elementos parecidos y cercanos), no mueve nada.
- **Solo ajusta cuando el modelo se desvía del PDF.** Si lo que se desvía
  es lo declarado porque el escritor recorta o escala a propósito, no se
  pelea con el escritor.
- **Tolerancias medidas, no inventadas:** posición 12,0 pt, tamaño 2,0 pt,
  ajuste 0,5 pt, sangría 1,0 pt (`src/config.rs`).
- **Nunca hace fallar una conversión:** si algo falla al escribir o releer
  el borrador, el resultado es el borrador sin ajustar.
- **Aplica a todo:** franjas, imágenes, tablas, textos y figuras. Las
  imágenes en línea y los cuadros de texto solo se verifican en esta
  versión.

### VERA con ojos (verificación aparte)

`src/bin/vera_ojos.rs` es otra herramienta, separada del flujo de
conversión: renderiza el `.docx` con LibreOffice y el PDF original con
`pdftoppm`, y compara las **imágenes** página por página y por zonas. No
toca `nwish`, no cambia sus códigos de salida y no se ejecuta durante la
conversión. Es el complemento por píxeles de la comparación por geometría
de VERA.

### El sentido contrario: Word → PDF

`src/docx.rs` lee el `.docx` a un modelo, `src/diseno.rs` lo diseña (corta
los párrafos en renglones según el ancho útil, los reparte en páginas,
coloca las tablas repitiendo la fila de encabezado, las imágenes y los
encabezados y pies) y `src/pdf.rs` escribe el PDF. El trazado de glifos lo
hace `rustybuzz` y la lectura de fuentes `ttf-parser`.

### Módulos principales (líneas medidas en el árbol de la v0.49; la estructura sigue vigente)

| Módulo | Líneas | Papel |
| ------ | ------ | ----- |
| `src/reconstruccion.rs` | 14.238 | Reconstrucción: líneas, párrafos, títulos, tablas, listas, figuras, columnas |
| `src/docx_salida.rs` | 6.125 | Escritura del `.docx` (ZIP + XML de Word) |
| `src/reconstruccion_tablas.rs` | 5.132 | Detección y armado de tablas |
| `src/pdf_entrada.rs` | 3.942 | Lectura del PDF (lopdf solo abre el archivo) |
| `src/vera.rs` | 3.055 | Comparar/alinear (VERA) |
| `src/pdf_entrada_interprete.rs` | 2.710 | Intérprete de los content streams del PDF |
| `src/pdf_entrada_texto.rs` | 1.868 | Texto: fuentes, ToUnicode, anchos, tokens |
| `src/vera_ojos.rs` | 1.930 | Verificación visual por píxeles (aparte) |
| `src/pdf_a_word.rs` | 1.785 | Orquestación PDF → Word + reporte |
| `src/docx.rs` | 1.511 | Lectura del `.docx` (Word → PDF) |
| `src/pdf_entrada_color.rs` | 1.286 | Espacios de color y conversión a RGB |
| `src/pdf_entrada_imagenes.rs` | 974 | Extracción y decodificación de imágenes |
| `src/verificacion_visual.rs` | 994 | Puntuación visual (0,5 palabras + 0,3 colores + 0,2 imágenes) |
| `src/pdf_entrada_cifrado_aes.rs` | 786 | Descifrado AES-256 (V=5, R=5/R=6) |
| `src/config.rs` | 303 | Configuración y tolerancias |
| `src/modelo.rs` | 260 | Modelo de documento compartido |

El árbol completo son **102.723 líneas** de Rust (`src/` + `src/bin/`), una
sola librería (`nwish`), sin `unsafe`.

---

## 4. Librerías: qué es externo y qué es propio (y por qué)

La frontera del proyecto es clara: **las piezas básicas son externas; el
corazón del motor es propio**. Leer un PNG o multiplicar matrices no es el
motor. Interpretar un PDF, decidir qué es una tabla o ajustar la geometría
sí lo es, y eso se escribe aquí.

### Dependencias externas reales (`Cargo.toml`)

| Dependencia | Versión | Para qué se usa |
| ----------- | ------- | --------------- |
| `lopdf` | 0.31 | Abrir el PDF y dar acceso a sus objetos y streams ya descomprimidos. Nada más: el intérprete y la decodificación de fuentes son propios |
| `zip` | 2 | Leer y escribir ZIP (un `.docx` es un ZIP) |
| `quick-xml` | 0.37 | Leer y escribir el XML de Word |
| `printpdf` | 0.7 | Escribir el PDF (Word → PDF) |
| `ttf-parser` | 0.21 | Leer métricas de fuentes TrueType |
| `rustybuzz` | 0.14 | Trazado (shaping) de glifos en Word → PDF |
| `png` | 0.17 | Leer/escribir PNG |
| `image` | 0.24 | Decodificar PNG/JPEG (sin sus formatos por defecto) |
| `jpeg-decoder` | 0.3 | Leer las muestras crudas de los JPEG (para convertir CMYK/YCCK con matemática propia) |
| `jpeg2k` | 0.11 | JPEG 2000 |
| `hayro-ccitt` | 0.5 | Fax CCITT (G3/G4) |
| `hayro-jbig2` | 0.4 | JBIG2 |
| `flate2` | 1 | Descompresión zlib/flate |
| `brotli-decompressor` | 4 | Descompresión Brotli en Rust puro (antes se cargaba una `.so` del sistema, que en móviles casi seguro falla) |
| `sha2` | 0.11.3 | SHA-256 (cifrado AES-256) |
| `aes` | 0.8.4 | AES (cifrado AES-256) |

Todas son librerías libres (MIT/Apache). Ninguna es un SDK de conversión:
ninguna sabe qué es una tabla, un párrafo ni un `.docx`. El motor las usa
como piezas y pone la inteligencia encima.

### Código propio (el corazón del motor)

- **El intérprete de PDF** (`pdf_entrada_interprete.rs`, `pdf_entrada_texto.rs`):
  operadores de texto, resolución de fuentes, `ToUnicode`, medición de
  anchos. Incluye los anchos de los 14 tipos estándar de PDF
  (`anchos_base.rs`, generados desde los AFM de URW base35, clones
  métricos de Helvetica/Times/Courier) para medir el texto cuando el PDF
  no trae `/Widths`.
- **La reconstrucción** (`reconstruccion*.rs`): líneas, párrafos, títulos,
  tablas, listas, figuras, columnas, notas al pie.
- **La escritura del Word** (`docx_salida.rs`): el ZIP y el XML se escriben
  a mano, corrido a corrido, con el orden de hijos de `w:pPr` correcto y
  las notas al pie en un `word/footnotes.xml` real.
- **VERA** (`vera.rs`, `vera_ojos.rs`): la comparación y el ajuste.
- **El color** (`pdf_entrada_color.rs`, `pdf_entrada_imagenes.rs`): toda la
  matemática de conversión de color (ver §5).
- **El cifrado** (`pdf_entrada_cifrado_aes.rs`): AES-256 completo (ver §5).
- **La reparación** (`pdf_reparacion.rs`): recuperar PDFs con la cabecera,
  la tabla xref o el tráiler dañados.

**¿Por qué se hizo así?** Porque si el corazón lo pone otro, el proyecto no
aprende, no controla la fidelidad y no puede arreglar nada sin esperar a
ese otro. Las piezas externas se cambian cuando conviene; el corazón no se
externaliza.

---

## 5. Algoritmos propios: qué lo hace único

### Detección de tablas: una tabla es una estructura, no líneas sueltas

El motor no convierte en tabla cualquier cosa alineada en columnas. Una
región de líneas solo se convierte en tabla si es fiable, y las líneas
envueltas dentro de una celda se unen en un solo párrafo: si el texto de
dos líneas consecutivas, unido con un espacio, no cabe en el ancho útil de
la celda, el salto de línea del PDF es un envolvimiento del mismo párrafo
porque la celda es angosta, no un párrafo distinto. Las líneas que no se
unen quedan como párrafos separados (por ejemplo, las dos líneas de una
firma caben en la celda y no se unen). La puerta que manda es **31 tablas
reales**: la puerta anterior («40 tablas») se retiró porque contaba 9
tablas falsas (prosa detectada como tabla).

### Dos columnas con columnas reales de Word

Cuando el texto corrido va a dos columnas, el motor no lo mete en cuadros
de texto fijos. Selecciona las palabras del PDF original y las divide con
columnas reales de Word (`<w:cols w:num="2"/>` en la sección). El texto
sigue siendo texto fluido y editable, y Word decide dónde corta cada
columna al paginar.

### Color: fórmulas propias, calibradas contra la realidad

Un PDF puede traer el color en CMYK, YCCK, Lab o con un perfil ICC. El
motor no delega esa conversión: la hace con su propia matemática,
calibrada midiendo contra renderizadores reales.

- **YCCK (JPEG CMYK):** la conversión que usa el motor es
  `f = (255 − c0) / 255`, `R = (c3 − 1,402 × (c2 − 128)) × f`,
  `G = (c3 + 0,34414 × (c1 − 128) + 0,71414 × (c2 − 128)) × f`,
  `B = (c3 − 1,772 × (c1 − 128)) × f`. Los signos de crominancia están
  invertidos respecto a la fórmula estándar, y es deliberado: así es como
  salen bien las imágenes reales. (Un intento de «corregirla» al estándar
  se midió, salió mal y se revirtió.)
- **Lab → RGB:** Lab → XYZ (con el punto blanco del documento) →
  adaptación D50 → D65 con la matriz de Bradford → XYZ a sRGB lineal →
  gamma.
- **CMYK sólido:** calibración propia por ajuste sobre una rejilla de 500
  muestras contra un renderizador con ICC: error medio absoluto ≈
  2,4/4,1/4,7 sobre 255, y con el blanco exacto (0,0,0,0 → 255,255,255)
  para que los rectángulos blancos se sigan detectando como blancos.

**Límite honesto:** el color que pasa por un perfil ICC se convierte sin
aplicar el perfil. Un panel de la contraportada de un documento de control
sale #C9CCCE en vez del gris #D8D7D7 medido. Un motor ICC real es una
decisión de capacidad (cientos de líneas), no un arreglo de esta versión.
Está declarado en `TESTS.md` y no se esconde.

### Cifrado AES-256: el hueco que dejaba la librería

`lopdf` 0.31 solo descifra el manejador estándar RC4 (V=1/2, R=2/3): su
código rechaza V>2/R>3. El módulo propio (`pdf_entrada_cifrado_aes.rs`)
cubre el hueco para el cifrado estándar AES-256 (V=5, R=5 y R=6, norma ISO
32000-2 §7.6.4.3, algoritmos 2.A y 2.B): busca el diccionario Encrypt,
deriva la clave, descifra strings y streams y quita `/Encrypt` del
tráiler. Con una diferencia deliberada respecto a `lopdf`: aquí también se
baja a las cadenas anidadas en diccionarios y arrays (las de `/Info`,
anotaciones…), porque en el archivo van cifradas igual; `lopdf` las deja
cifradas y salen como basura en los metadatos del Word.

Sin contraseña, o con una incorrecta, la conversión se niega con el error
**E006** y el código de salida no es 0. Residuales declarados: no se aplica
SASLprep a la contraseña (las contraseñas ASCII, el caso cubierto por los
fixtures, no cambian) y el cifrado por certificado queda fuera.

### Dos modos de salida, porque un solo Word no sirve para todo

- **«Fiel al PDF»** (por defecto, `--modo fiel`): anclas, secciones,
  formas y medidas exactas. Máxima fidelidad: para libros y documentos
  donde importa que se vea igual.
- **«Editable limpio»** (`--modo limpio`): párrafos fluidos con estilos
  reales de Word, sin anclas, sin secciones de columna, sin bandas ni
  espaciadores medidos. Fácil de editar: para documentos de trabajo.
  VERA no se aplica en este modo, porque sus sangrías medidas
  reinyectarían el formato directo que el modo quita.

Existen porque son dos necesidades distintas y un solo modo traiciona a una
de las dos.

### Caracteres sin tabla ToUnicode

El motor no tiene una lista cerrada de caracteres: pasa cualquier carácter
Unicode que el PDF declare. Y cuando una fuente no trae `ToUnicode` (típico
de fuentes LaTeX), aplica su propio mapa de los caracteres de control
(0x00–0x1F) según las tablas de Knuth, más ligaduras. El texto no se
pierde por no estar en una lista.

---

## 6. Disciplina de calidad: cómo se decide que algo está bien

- **Cada arreglo es una regla general para cualquier PDF, nunca un parche
  para un documento.** Cada corrección se escribe primero como una frase:
  qué pasa y por qué pasa. Si no se puede generalizar, se declara como
  límite. En el código no hay ninguna rama que decida según el nombre de
  un documento.
- **Cada arreglo se mide en los 4 documentos de control y se rechaza si
  mejora uno y empeora otro.** La puerta que manda es que ninguna
  corrección mejore un documento y empeore otro.
- **Precisión antes que velocidad.** El motor ya es rápido; la velocidad
  que sobra se gasta en ser más acertado (doble pase de verificación,
  detección de espacios más cuidadosa, detección de tablas más estricta,
  validación del XML de salida).
- **El motor nunca inventa contenido que el PDF no tiene.** No genera
  índices, ni marcadores, ni contenido que no esté en el original.
- **Verificación contra los originales, no contra sí mismo.** Los números
  de `TESTS.md` se miden contra los documentos originales (palabras,
  tablas, imágenes, páginas en LibreOffice y revisión visual), y la
  prueba decisiva es abrir el `.docx` en Microsoft Word real.

Resultados históricos de la v0.49 (los vigentes, v0.72, están en `TESTS.md`): suite unitaria **532
pruebas de biblioteca + 11 del binario, 0 fallos**; corpus de regresión de
310 PDFs **92 limpios / 150 con avisos / 68 con falla** y colección pequeña
de 41 PDFs **15 / 26 / 0**, sin cambios de clase entre v0.48 y v0.49;
libro de prueba A (230 pp) **99,33 % de palabras (57.139/57.522), 31
tablas, 291/291 imágenes**, VERA compara 1.445 elementos sin
desincronización; registro de prueba (740 pp) **100 % de palabras y 740
páginas exactas** en LibreOffice.

Los errores tienen código propio (E000–E010): E001 archivo no legible, E002
cabecera rota, E003 xref/tráiler, E004 sin páginas, E005 sin contenido
legible, **E006 cifrado sin contraseña**, E007 flujo truncado, E008 imagen
incompleta, E009 límite de recurso, E010 error al escribir el `.docx`.

---

## 7. Qué NO hace todavía (límites honestos)

- **Color con perfil ICC:** convierte sin aplicar el perfil (ver §5). Un
  motor ICC real está pendiente como decisión de capacidad.
- **VERA compara geometría declarada, no dónde dibuja Word.** La prueba
  decisiva sigue siendo Microsoft Word real.
- **El pie de una figura (23.3) sigue cortado** por la foto anclada encima
  en un documento de control.
- **Cifrado por certificado** (clave privada RSA del destinatario):
  pendiente, sin fixture positivo posible.
- **Proteger con contraseña el `.docx` de salida:** pendiente.
- **Formas complejas y SmartArt:** avisan; las formas básicas
  (rectángulo, elipse, línea, cuadro de texto) se convierten, las curvas
  quedan como imagen.
- **Vídeo:** no se convierte; avisa (la imagen del póster se queda si la
  hay).
- **Escritura a mano:** el motor no es OCR; las páginas que son solo
  imagen no dan texto (eso lo cubre el motor Nwish OCR, proyecto aparte).

---

## 8. Preguntas frecuentes

**¿Necesita internet?**
No. Todo es local: lee el PDF, convierte y escribe el Word en la misma
máquina. Sin cuentas, sin subidas, sin servicios.

**¿Usa librerías de otros?**
Sí, para las piezas básicas (abrir el PDF, leer y escribir ZIP y XML,
decodificar imágenes, cifrado AES). El corazón —interpretar el PDF,
reconstruir la estructura, detectar tablas y columnas, VERA, el color y el
descifrado AES-256— es código propio. Ver §4.

**¿Por qué no usa un SDK comercial?**
Porque el motor es del proyecto: gratis, sin anuncios y sin depender de
que un proveedor siga existiendo o siga cobrando lo mismo. Ver §2.

**¿Por qué dos modos de salida?**
Porque «que se vea igual» y «que sea fácil de editar» son dos necesidades
distintas. El modo fiel clava la fidelidad con anclas y medidas; el modo
limpio entrega párrafos fluidos con estilos de Word. Ver §5.

**¿Qué pasa si el PDF tiene contraseña?**
Con `--password` se abre (AES-256 y RC4). Sin ella, o con una incorrecta,
la conversión se niega con el error E006.

**¿Cómo se verifica que una conversión salió bien?**
Tres capas: la suite unitaria (532 + 11 pruebas en verde), el corpus de
regresión (310 + 41 PDFs, sin cambios de clase entre versiones) y los
documentos de control medidos contra sus originales (palabras, tablas,
imágenes, páginas y revisión visual). Y la prueba decisiva: abrir el
`.docx` en Microsoft Word real.

**¿El motor inventa contenido?**
No. No genera índices, marcadores ni texto que no esté en el PDF original.
Si algo no se puede convertir tal cual, lo degrada de forma visible o
avisa en el reporte.

**¿Dónde está el código?**
Todo en este repositorio: `src/` (una sola librería `nwish`), `Cargo.toml`
(dependencias), `TESTS.md` (resultados de pruebas) y este documento.
Licencia Apache-2.0.
