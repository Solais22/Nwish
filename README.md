# Nwish — motor offline de conversión PDF ⇄ Word, en Rust


![Antes y después: a la izquierda el PDF original, a la derecha el Word convertido con Nwish v0.61](demo/antes-despues.svg)


**Qué muestra la comparación (v0.61, documento de ejemplo de 3 páginas):** el Word trae 733 palabras (el PDF, 738 por pdftotext y 744 por el conteo del motor; la diferencia es tokenización), las 2 tablas (la de datos, 6 filas × 4 columnas con las 24 celdas exactas, y la de las fotos, sin bordes), las 3 formas nativas (rectángulo azul, elipse verde, línea roja) en su página y visibles como en el original (en la v0.58 la elipse y la línea no se veían en Word porque flotaban ancladas fuera de la página; desde la v0.59 las formas que abren una página salen en línea, en su propio párrafo), y el texto dentro de su cuadro, sin encimarse con el párrafo, la figura y las dos fotos en su sitio, con su tamaño original. El párrafo de introducción de «Imágenes» ya no se parte (en la v0.58 dejaba «El» solo en una línea). El convertido pagina en 4 páginas frente a 3 del original (eran 5 en la v0.54): queda un derrame de 16 palabras en la página 3. En la v0.61 el demo cambia respecto a la v0.60 (document.xml distinto): R21 quita una sangría derecha imposible (w:right=4803) de un párrafo que se centraba falsamente en la mitad de la página; lo nuevo son las viñetas con el marcador 0x7F, los rectángulos redondeados como formas, el texto dentro de las formas, la guarda de frontera de tabla, los encabezados numerados en párrafo propio, las referencias con sangría francesa, los checkmarks sin ToUnicode, las sangrías imposibles corregidas, VERA de contención y vera-ojos con WordCraft (ver TESTS.md). Nota: la similitud visual que reporta el motor baja a 63,3% (era 99,2%) porque su modelo de página va por saltos explícitos y el convertido ya casi no lleva — el render trae las 733 palabras y la comparación por contenido da 98,5%.


Nwish es el motor de conversión de documentos de [Amaranto](https://github.com/Solais22/amaranto):

convierte PDF a Word (`.docx`) y Word (`.docx`) a PDF, **sin internet, sin
servidor y sin ningún SDK rentado**. Todo el código —lectura de PDF y de
`.docx`, reconstrucción de líneas, párrafos y tablas, diseño y paginación,
escritura de PDF y de `.docx`— está escrito en Rust en este repositorio.


Versión actual: **0.61.0**. Licencia: **Apache License 2.0** (ver `LICENSE`).


## Qué hace


- **PDF → Word** (`.pdf` → `.docx`): extrae el texto con su posición, lo
  reconstruye en líneas, párrafos, títulos y tablas, y escribe un `.docx`
  real (ZIP + XML de Word). Detecta tablas (con y sin bordes, giradas),
  columnas, listas, notas al pie y texto girado; convierte las imágenes
  incrustadas (JPEG, PNG, JPEG 2000, CCITT G3/G4, JBIG2, CMYK/YCCK) y
  conserva fuentes, tamaños, colores y posiciones.

- **Word → PDF** (`.docx` → `.pdf`): lee `word/document.xml`,
  `word/styles.xml` y `word/numbering.xml`, mide el texto con las métricas
  reales de las fuentes, corta renglones, justifica, pagina y escribe el
  PDF con las fuentes incrustadas.

- **PDF cifrado**: abre PDFs protegidos con **AES-256** (revisión 5 y 6) y
  RC4 con contraseña de usuario o de propietario. Sin contraseña, o con
  una incorrecta, la conversión se niega con el error **E006** y el
  código de salida 1.

- **VERA** (Verificación Estructural por Referencia y Ajuste): compara la
  geometría declarada del `.docx` generado contra el PDF original
  (posición, tamaño y color de cada elemento) y la ajusta; `vera-ojos`
  (binario aparte, `src/bin/vera_ojos.rs`) hace la misma comparación
  **por píxeles**, renderizando ambos documentos.


## Ejemplo visual


[EJEMPLO.html](EJEMPLO.html) muestra, página por página, un documento
antes y después de la conversión: a la izquierda el PDF original y a la
derecha el Word que genera Nwish. El documento es un ejemplo original
de 3 páginas sobre el propio motor (encabezados, tabla, figura, cuatro
formas vectoriales, dos fotografías reales del autor — un atardecer en
la playa en vertical y otro en horizontal, una al lado de la otra — y
listas), generado con el script `demo/generar-ejemplo.py` (la figura con
`demo/generar-diagrama.py`; las dos fotos van en la carpeta `fotos/`
junto al script y no forman parte del repositorio); la página se
regenera con `demo/construir-ejemplo-html.py` y **se actualiza con cada
versión del motor, con el mismo documento original, para que se vea cómo
mejora la conversión versión a versión**. Las imágenes van incrustadas en
el HTML porque el repositorio no incluye binarios sueltos. El Word
convertido, renderizado con LibreOffice, sale en 4 páginas (eran 5 hasta
la v0.54), así que los pares de la página se arman
por contenido, no por número de página.


## Construir


```sh
cargo build --release
```

El binario queda en `target/release/nwish` (y `target/release/vera-ojos`).
Solo hace falta una toolchain estable de Rust; las dependencias se
descargan de crates.io (`Cargo.lock` fija las versiones exactas).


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

La suite tiene **678 pruebas de biblioteca + 11 + 2 + 11 del binario** (v0.61,
0 fallos). La mayoría son pruebas unitarias autocontenidas; unas pocas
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

- `TESTS.md` — resultados de pruebas anonimizados (v0.61): suite,
  corpus de regresión y documentos de control con etiquetas genéricas.
- `COMO-FUNCIONA.md` — qué es el motor, cómo funciona por dentro, por qué se hizo así y qué lo hace único (arquitectura, librerías propias y externas,
algoritmos, VERA, color, cifrado, límites).
- `demo/diagrama-flujo.html` — diagrama de flujo animado del motor (leer → extraer → reconstruir → escribir → verificar → Word), con sus ramas.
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
