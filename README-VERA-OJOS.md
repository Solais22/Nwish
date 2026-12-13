# VERA con ojos (v0.45)

Verificación visual por píxeles: renderiza el `.docx` con
LibreOffice headless a PDF y el PDF original con `pdftoppm`, y
compara las IMÁGENES (no la geometría declarada). Es lo que VERA
(v0.41, `src/vera.rs`) no ve: el chequeo visual del motor decía
100,0% en el padrón y no cazaba el título solapado sobre el
membrete, la banda más oscura ni los nombres partidos en dos
renglones.

## Uso

```sh
vera-ojos original.pdf convertido.docx [--dpi 100]
    [--paginas 1,2,100,370] [--salida informe.txt]
    [--overlay DIR] [--mantener-png DIR]
```

O integrado en la conversión (v0.46):

```sh
nwish pdf-a-word entrada.pdf salida.docx --vera-ojos
```

Con `--vera-ojos`, `nwish` convierte y luego ejecuta `vera-ojos`
sobre el PDF y el Word y añade su informe al final; si encuentra
desajustes visuales, la salida es 2 aunque la conversión no tuviera
avisos. El flag vale antes o después del subcomando. Sin el flag,
la conversión imprime el comando exacto para correrla a mano:

```
Verificación visual no ejecutada: para comparar el render del Word
con el PDF original, corre: vera-ojos entrada.pdf salida.docx
```

La verificación visual tarda minutos en documentos grandes
(LibreOffice: ~4 min para el padrón de 740 páginas en esta VM) y
por eso es opcional y va al final: la conversión normal no se
ralentiza ni cambia su código de salida por ella.

Requiere en el PATH: `soffice` (LibreOffice), `pdftoppm`,
`pdftotext` y `pdfinfo` (poppler-utils).

El trabajo temporal (el PDF del Word, ~40 MB en el padrón) vive
en el directorio temporal del sistema (`TMPDIR` o /tmp): si /tmp
está lleno, corre con `TMPDIR=~/workspace/... vera-ojos ...`.
Cada corrida usa un perfil propio de LibreOffice dentro de ese
temporal, así que dos corridas simultáneas no se bloquean con el
`.lock` del perfil común y un bloqueo viejo no tumba la
conversión. Si una corrida falla con «LibreOffice no dejó el PDF
del Word», lo primero es mirar el espacio en el temporal.

Códigos de salida: **0** = sin desajustes visuales;
**2** = se encontraron desajustes (el informe dice cuáles, con
página y región); **1** = error (falta una herramienta, no se pudo
renderizar). En caso de error NO se escribe informe: un informe
parcial diría «Sin desajustes» y mentiría.

Páginas muestreadas (si no se pasa `--paginas`): la 1, la 2 y 6
repartidas por todo el documento, más la última (9 en un documento
de 740 páginas). `--overlay DIR` guarda un PNG rojo/azul por
página muestreada (rojo = solo en el PDF, azul = solo en el Word,
gris = coincidente). `--mantener-png DIR` guarda los renders en
gris de cada página muestreada.

## Qué detecta

| Desajuste | Cómo se mide | Umbral |
|---|---|---|
| Zona superior que difiere | % de píxeles del 25% superior con \|Δ\| > 40, Y % de tinta que difiere | > 15% de gris Y > 8% de tinta (v0.47; antes 10%) |
| Banda más oscura / negro nuevo | % de la zona superior con negro nuevo en bloque macizo (erosión 5×5) | sólido > 1% (v0.47; antes fracción total > 5%) |
| Título sobre el membrete | % del contenido de tono medio del membrete con tinta nueva oscura | > 1% |
| Banda (tira gris) más oscura/clara | gris mediano de la tira en el mismo rectángulo, ambos renders | \|Δ\| > 25 |
| Renglones partidos | pasos cortos de inicio a inicio, agregados sobre la muestra, Y exceso de renglones por pdftotext | exceso ≥ 3 Y pdftotext > +5% (v0.47; antes solo pasos) |
| Renglones partidos (pdftotext) | renglones de texto totales, PDF frente a Word renderizado | > +5% |
| Repaginación | páginas del Word frente a páginas del PDF | fuera de [0,90; 1,10] |

La zona superior llevaba la doble condición desde v0.46: el gris
solo contaba como defecto un fondo desplazado en vertical (la
cabecera de la tabla 29 pt más abajo en el Word del padrón: gris
~20% con la tinta en 4,4%, el membrete pixel-idéntico), mientras
que un defecto real crea o quita tinta. El umbral de tinta bajó de
10% a 8% en v0.47: el techo benigno medido en TODAS las páginas de
los 4 documentos es 6,0% (primaria pp. 9–12, con gris 19,5% > 15%)
y el defecto más bajo es 11,3% (padrón v0.43 p. 2); el 8% queda
centrado en el hueco [6,0 … 11,3]. El negro nuevo cambió de medida
en v0.47: la fracción total ya no decide, porque medida en TODAS
las páginas el ruido benigno llega a 5,2% (evolución p. 21: el
título sale en negrita sustituta y reenvuelto a dos líneas, mismo
título, solo más grueso; pp. 15/16/19: 4,9–5,0%) y el caso a cazar
(Cosmos p. 34, docx v0.45: figura oscura desplazada, 4,7–4,8% en
dos corridas) queda DENTRO del ruido — ningún umbral sobre la
fracción total los separa, y el 5% vigente ya daba falsos positivos
en evolución (pp. 16 y 21) cuando se muestreaban. Lo que separa es
la solidez: un fondo o una figura nuevos son un bloque macizo y las
letras son trazos finos que una erosión 5×5 borra (defecto real
9,6–12,9% de la zona en sólido; figuras 3,2–4,7%; benigno máx.
0,59%; umbral sólido > 1%).

La comparación por zonas (rejilla 6×4) solo se hace en la página
1: si el Word repagina, a partir de la página 2 el contenido del
cuerpo se desplaza y comparar por índice enfrenta páginas
distintas. La zona superior sí se compara en todas las páginas
muestreadas (el membrete, el título y el encabezado se repiten en
todas). Los renglones se cuentan dentro de cada render, así que
tampoco necesitan alinear contenido.

El gris es luma Rec. 601 (0,299 R + 0,587 G + 0,114 B, la misma
que PIL), NO el `to_luma8` del crate `image` (Rec. 709). La
diferencia importa: el logo rojo del membrete da 54 en 709
(< 60, «negro») y 76 en 601 (tono medio); medir en 709
desplazaba la tinta y el negro nuevo (misma p. 1 del padrón:
tinta 3,1% en 709 frente a 0,6% en 601). Todos los umbrales se
calibraron con PIL/601. El test `desde_bytes_usa_luma_rec_601`
fija la fórmula.

El umbral de paso corto es 0,90 × paso modal, comparado en coma
flotante: con el umbral en entero, (28 × 0,90) as u32 = 25 y el
paso partido de 25 px del padrón v045 (25/28 = 0,89) quedaba
fuera por el truncamiento. El 0,90 queda entre el 0,89 de los
partidos y el 0,93 de la variación normal de los pasos.

## Qué cazó en el padrón v0.43 (verificado 2026-12-05)

Con `padron-v043.docx` (LibreOffice, 826 páginas frente a 740
del PDF; informe en `prueba/v045-tmp/vera-ojos-v043/`):
**39 desajustes**.

- **Título sobre el membrete**: tinta nueva 1,9–4,6% en las
  páginas muestreadas 2–740 (p. 107: 4,1%); zona superior difiere
  35,4–36,9% en las páginas completas.
- **Banda más oscura**: negro nuevo 14,7–17,7% en TODAS las
  páginas muestreadas (p. 1: 14,7%, p. 740: 17,7%): el contorno
  del membrete, blanco en el PDF, sale negro en el Word. La tira
  gris en sí mide 136–137, igual que en el PDF (141): el 73 de
  la comparación v0.43 no se reproduce con este render de
  LibreOffice — lo que se reproduce es el fondo negro
  (transparencia SMask no compuesta).
- **Nombres partidos**: 58 pasos cortos en el Word frente a 0
  en el PDF (7 en p. 1, 12 en p. 107, 6–8 en el resto); 91.698
  renglones frente a 84.284 (+8,8%).
- **Membrete ausente en las páginas de desbordo** (hallazgo nuevo):
  la p. 2 del Word trae solo 10 renglones y ningún membrete; la
  zona superior difiere 22,4%.
- **Repaginación**: 826 frente a 740 (+12%).
- **Alineación del cuerpo (p. 1)**: la columna NOMBRE
  (x 198–396 pt) difiere 29–40% en las filas 1–4 de la rejilla.

Nota sobre el 1.014: la primera corrida de esta herramienta y un
render manual dieron 1.014 páginas para este mismo archivo, pero
tres renders posteriores (la herramienta, manual con perfil nuevo
y manual con el perfil común) dan 826, y el conteo de renglones
apenas cambia (92.262 frente a 91.698, +0,6%). 23% más páginas
con los mismos renglones apunta a una sustitución de fuente con
mayor alto de línea en aquellos renders, no a otro documento;
la cifra 826 es la reproducible y es la que vale.

## Qué cazó en el padrón v0.45 (salida del binario propio)

Con `prueba/v045-tmp/padron-v045.docx` (826 páginas; informe en
`prueba/v045-tmp/vera-ojos-v045/`): **32 desajustes**. El cuerpo
es idéntico al v043 (mismos 58 pasos cortos, mismos 91.698
renglones, misma tinta 1,9–4,6%): el título solapado y los
nombres partidos siguen ahí. Lo que cambia es el membrete: el
negro nuevo cae de 14,7–17,7% a solo 2,2% en p. 740 (en p. 1
queda 2,0%, justo en el umbral del 2%, sin aviso) y la zona
superior difiere ~20% en vez de ~36%. El motor v045 mejoró el
membrete; el cuerpo, no.

## Cordura con Cosmos (2026-12-05)

Con Cosmos (230 pp) convertido por el binario propio
(`prueba/v045-tmp/cosmos-v045.docx` → 293 páginas en LibreOffice,
+27%): la herramienta corre sin romperse y caza la repaginación,
pero los detectores de zona son ruidosos en un libro — la
comparación por índice enfrenta páginas distintas cuando hay
repaginación, y el aviso «negro nuevo» (pensado para el
membrete) salta en pp. 2, 34 y 67 por figuras oscuras colocadas
en otro sitio. El detector de pasos cortos da 18 frente a 8 en
el PDF mientras `pdftotext` dice −7,0% de renglones (sin partidos):
en prosa con interlineados variados la señal de pasos cortos no
es fiable; la de `pdftotext` es la que manda si discrepan. 37
desajustes en total, casi todos de zona en p. 1 (portada: el Word
cambia el tamaño de página y la imagen no cae en su sitio).

## Integración

Desde v0.46, `nwish pdf-a-word` acepta `--vera-ojos` (ver Uso
arriba): convierte y luego ejecuta `vera-ojos` (el binario junto
a `nwish`) sobre el PDF y el Word, y añade su informe al final.
Sin el flag, la conversión imprime el comando exacto para correrla
a mano. La conversión en sí no cambia: sin el flag no se ejecuta
nada más, y con el flag el `.docx` es el mismo (verificado:
`document.xml` idéntico con y sin el flag).

## Qué cambió en v0.46 (afinación de zona y umbrales)

- **Zona superior, doble condición.** La causa del ~20%
  sistemático en el padrón v0.45 NO era un desplazamiento global
  del membrete (el mejor desplazamiento global es dy=0; el
  membrete es pixel-idéntico en las filas 0–230 px): es la
  cabecera de la tabla 29 pt más abajo en el Word (y=294 px en el
  PDF, y=335 px en el Word; en p. 1, +78 pt, porque el membrete va
  42 pt más abajo). El bloque de título ocupa una línea más en el
  Word (título centrado solo; fecha en las líneas siguientes) y
  empuja la tabla hacia abajo. El gris contaba ese fondo gris
  desplazado como «diferente» (~20%) aunque la tinta difiriera
  solo 4,4%. Ahora la zona avisa solo si difieren el gris (>15%)
  Y la tinta (>10%): el padrón pasa de 20 a 12 desajustes (las 8
  entradas sistemáticas de pp. 2–740 desaparecen; p. 1 sigue
  avisando: gris 36,3%, tinta 15,2%) y los 3 detectores siguen
  callados (negro nuevo máx. 2,0%, tinta nueva máx. 0,5%,
  partidos 0–1).
- **Negro nuevo: umbral 2% → 5%.** Ver la tabla de arriba.
- **Puerta multi-documento (antes/después, mismo docx v0.45):**
  Cosmos 36 → 34, padrón 20 → 12, primaria 14 → 7, evolución
  12 → 8. Ningún documento empeora: lo que desaparece es, en
  cada caso, la misma firma (gris desplazado con tinta
  conservada, o negro nuevo por negrita sustituta); los
  detectores de defectos reales siguen disparando en los cuatro
  (Cosmos: negro nuevo pp. 2 y 67, repaginación, partidos;
  primaria: partidos, rejilla p. 1; evolución: título sobre el
  membrete p. 1, zona p. 8, partidos).
- **Padrón v0.43 (los 3 defectos):** título sobre el membrete en
  8 páginas (tinta nueva 1,9–4,6%), nombres partidos (58 pasos
  cortos, +8,8% renglones, repaginación +12–37% según el render),
  zona p. 1 y p. 2. Total 24 (antes 32–39 según el render). La
  banda oscura NO se reproduce en los docx v0.43 supervivientes
  (negro nuevo ≤2,2% en los dos renders, 826 y 1.014 páginas):
  el 14,7–17,7% de WF no vuelve a aparecer; el detector dispara
  a 14,7% por construcción (umbral 5%) y el test lo fija con un
  fondo negro del 21,7%, pero en estos archivos no hay banda
  oscura que cazar.
- **Inestabilidad del render:** el mismo docx v0.43 renderiza
  826 páginas en una corrida y 1.014 en otra (la sustitución de
  fuente varía entre corridas); los conteos de desajustes se
  mueven ±1–8 entre corridas por eso. Los números de arriba son
  de corridas concretas; la señal estable es por detector, no el
  total exacto.

## Qué cambió en v0.47 (afinación de umbrales con ojos)

- **Negro nuevo: de fracción total (5%) a negro SÓLIDO (> 1%).**
  Ningún umbral sobre la fracción total separa el caso Cosmos
  p. 34 (4,7–4,8% en dos corridas, figura oscura desplazada por
  la repaginación) del ruido benigno (5,2% en evolución p. 21:
  título en negrita sustituta reenvuelto a dos líneas, verificado
  a ojo; 4,9–5,0% en pp. 15/16/19), y el 5% vigente ya daba
  falsos positivos en evolución (pp. 16 y 21) cuando se
  muestrean. Dos discriminadores baratos tampoco separan
  (lejos-de-tinta: 4,45% caso frente a 4,43% benigno;
  concentración en rejilla 2×4: 17,15% frente a 17,80%). Lo que
  sí separa es la solidez: el negro nuevo que sobrevive a una
  erosión 5×5 sobre la rejilla muestreada (cada 2 px) es 3,2%
  (Cosmos p. 34), 3,5% (p. 2), 4,7% (p. 67) en las figuras y
  9,6–12,9% en el defecto real (padrón v0.43, fondo del membrete
  vuelto negro), frente a 0,59% como máximo benigno (evolución
  p. 6, todas las páginas) y 0,0% en primaria y en la muestra
  estratificada del padrón v0.46 (82 páginas, sólido 0,0% en
  todas). Umbral > 1% (hueco [0,59 … 3,16], márgenes 0,41 / 2,16).
  Verificado en PNG reales: el binario nuevo reproduce los
  valores de Python al 0,1% (p. 34: 3,2% frente a 3,16%;
  p. 67: 4,7% frente a 4,70%; evolución pp. 15/16/19/21:
  0,0–0,1%).
- **Tinta zona superior: 10% → 8%.** Segunda pata de la doble
  condición (gris > 15% Y tinta > umbral). Techo benigno 6,0%
  (primaria pp. 9–12, con gris 19,5% > 15%, donde la pata de
  tinta decide) y defecto más bajo 11,3% (padrón v0.43 p. 2,
  11,2% en la corrida fresca); el 8% queda centrado en el hueco
  [6,0 … 11,3] (márgenes 2,0 / 3,3). A 10% el margen del defecto
  era solo 1,3 pt y los renders oscilan ±2 pt entre corridas.
  Sin cambio de entradas en los 4 documentos de control: la
  p. 2 de v0.43 sigue avisando y la evolución p. 20 (tinta 8,8%)
  sigue bloqueada por la pata de gris (10,2% < 15%).
- **Renglones partidos: confirmación por `pdftotext`.** El exceso
  de pasos cortos solo avisa cuando `pdftotext` también cuenta
  > 5% más de renglones en el Word. En prosa los pasos solos son
  ruido (Cosmos 33 frente a 6 con `pdftotext` −10,7%; primaria
  47 frente a 7 con −7,0%; padrón 4 frente a 0 con +0,0%) y el
  conteo oscila 12→33 entre renders del mismo docx; cuando un
  renglón se parte de verdad los dos conteos crecen juntos
  (padrón v0.43: 58 pasos frente a 0 y +8,8% en la corrida
  fresca; evolución v0.46: 4 frente a 0 y +14,2%, sigue avisando).
- **Puerta multi-documento (antes/después, mismo docx v0.46,
  binario nuevo):** Cosmos 33 → 32, padrón 13 → 12, primaria
  5 → 4, evolución 8 → 8. Lo que desaparece en cada caso es
  exactamente el falso positivo de partidos; ningún documento
  empeora y ningún detector de defecto real deja de disparar
  (Cosmos v0.45 p. 34: negro sólido 3,2%, avisa; padrón v0.43:
  partidos 58v0 + negro sólido 9,6–12,4%, avisa).
- **Corpus sin cambios de clase:** KillerPDF 92/150/68 y py-pdf
  15/26/0. Los 4 archivos que la corrida cargada marcó FALLA por
  timeout de 30 s (2404.15506v4, 2501.02868v1, GeoTopo,
  GeoTopo-komprimiert) re-corridos solos con el binario nuevo
  convierten como AVISOS (rc=2; 129 s, 30 s, 47 s, 16 s).
- **Contenido con el binario nuevo** (document.xml idéntico a la
  base, sha256): Cosmos 57.139/57.522 palabras (99,33%), 31
  tablas, 291/291 imágenes; padrón 155.433/155.433, 740 pp LO
  exacto; primaria 2.150→2.190 (+40, en el límite, igual que
  v0.46); evolución 694→671. Tests: 439 lib + 11 bin, 0 fallos.
- **Rejilla p. 1: decisión de capacidad, 0 líneas.** Ver
  residuales. (Supersedido en v0.48, W6: la rejilla ya lleva
  segunda condición global, ver abajo.)

## Qué cambió en v0.48 (W6: rejilla por desplazamiento global)

- **La rejilla de p. 1 ya lleva segunda condición, GLOBAL, no por
  zona.** Un único desplazamiento vertical para toda la página (el
  que minimiza la diferencia de gris de la página entera, ±90 pt,
  paso 2 px) explica las zonas que son un desplazamiento
  sistemático, sin callar el desorden local: el ajuste global no
  lo arrastra una cabecera descolocada, como hacía la búsqueda de
  dy por zona (v0.47). Una zona señalada se silencia solo si con
  ese dy difiere ≤15% en gris Y ≤15% en tinta (misma doble
  condición que la zona superior, v0.46): el gris solo puede
  alinearse por fondos planos con el texto aún desordenado
  (primaria f1: el gris baja y la tinta sube). El informe imprime
  el dy encontrado (`Página 1: desplazamiento vertical global
  {:+} px ({:+.0} pt a {} ppp)`).
- **Medido con el binario propio, mismos .docx, antes/después en
  la misma sesión** (el binario base v0.48 de `vera_ojos.rs` es
  byte-idéntico al v0.47; los totales v0.47 citados en la tarea
  son de otra sesión de render y la lotería de LibreOffice los
  mueve ±1–8): Cosmos 32→32 (dy +0; portada, 22 zonas, sin
  cambio), padrón 12→8 (dy +60 px / +43 pt; rejilla 11→7: se
  silencia la fila 0 entera; quedan la fila 1 y la columna
  NOMBRE, desorden local real), primaria 11→11 (dy +0; rejilla
  8, sin cambio; una segunda corrida del mismo binario da 10 por
  lotería en un detector global), evolución 8→3 (dy −22 px /
  −16 pt; rejilla 5→0). Los 3 detectores siguen callados en el
  padrón (negro nuevo sólido 0,0%, tinta nueva ≤0,5%, partidos
  0). Padrón LO 740 pp exacto en ambas corridas.
- **El máximo de búsqueda se redondea a par** (125 px a 100 ppp
  → 124): con el máximo impar la rejilla de paso 2 caía solo en
  dy impares y un desplazamiento real de 30 px se medía como 29
  (test en rojo, 1 fallo, antes de la corrección).
- **Corpus sin cambios de clase:** KillerPDF 92/150/68 y py-pdf
  15/26/0, cero cambios por archivo frente a v0.47.
- **Contenido con el binario nuevo** (conversor sin tocar;
  `document.xml` sha256 idéntico al rebuild v0.47 en Cosmos y
  primaria): Cosmos 31 tablas; padrón 740 tablas; primaria 36
  tablas. Tests: 455 lib + 11 bin, 0 fallos.

## Qué cambió en v0.49 (W6: rejilla por tamaño de página distinto)

- **La rejilla de p. 1 ya no compara dos páginas distintas.** Si el
  tamaño de página del Word difiere del tamaño visible del PDF en
  más del 10 % en ancho o alto (`UMBRAL_TAMANO_PAGINA_DISTINTO`,
  una diferencia de papel como carta/A4 queda por debajo), la
  rejilla no decide por zonas: devuelve UNA sola entrada
  estructural, tipo nuevo `TamanoPaginaDistinto` («tamaño de página
  distinto», página 1 completa, con ambos tamaños en puntos), y dy
  = 0. El binario pasa el tamaño del render del Word ANTES de
  reescalarlo, que es donde se pierde esa información. Si el tamaño
  no difiere, el camino es el de v0.48 sin cambios (dy global + doble
  condición por zona). Los demás detectores no se tocan.
- **Por qué: medido, no supuesto.** En Cosmos la p. 1 del PDF es una
  doble portada en ventana CropBox 275×273 pt sobre carta 612×792
  pt (el render 850×1100 px lleva la doble portada solo en la banda
  central) mientras la p. 1 del Word es solo la contraportada en
  página cuadrada de 294×289 pt (render 409×401 px): el motor parte
  la doble portada en páginas sueltas. El reescalado anisótropo a
  850×1100 (×2,08 en x, ×2,74 en y) deforma el render del Word, y
  ni el reescalado uniforme (simulado: sigue 22/24 zonas), ni el
  mejor dy por celda (borde del rango ±125 px sin bajar del umbral),
  ni la mejor escala vertical por celda emparejan nada: en la
  mayoría de las celdas la tinta del PDF es 0,0–53 % y la del Word
  0,0–0,8 % (contenido ausente en un lado). Son dos páginas
  distintas; 22 avisos de zona mentían sobre un solo hecho.
- **Los otros caminos se midieron y NO se construyeron.** Estiramiento
  afín global (dy + escala, s 0,90–1,10): en el padrón explica 4/11,
  igual que el dy solo (la fila 0, que el dy +60 ya silencia), y en
  primaria 0/8; el mejor dy por celda del padrón es +59 en la fila 0
  y +105 en la fila 1 (la deriva crece con la profundidad: cabecera
  más abajo + paso de fila 30 px frente a 27 px, no un transformado
  global) y en primaria es inconsistente por fila. El reescalado
  uniforme con centrado no cambia el conteo de zonas de Cosmos
  (22/24). Quedan documentados en `INFORME.md` de W6 y en
  `analisis/` (`rejilla.py`, `rejilla2.py`, `sim_uniforme.py`).
- **Puerta multi-documento (antes/después, misma sesión, mismos
  .docx frescos; antes = binario v0.48, después = binario nuevo):**
  Cosmos 32→11 (22 zonas → 1 entrada estructural), padrón 8→8
  (dy +60 px; rejilla 7, sin cambio), primaria 11→11 (dy +0;
  rejilla 8, sin cambio), evolución 3→3 (dy −22 px; rejilla 0, sin
  cambio). Ningún documento empeora; los detectores de defectos
  reales siguen disparando (Cosmos p. 2 negro sólido 3,9 %;
  primaria y evolución con renglones partidos +11,9 % y +14,2 % por
  `pdftotext`). Padrón LO 740 pp exacto en ambas corridas.
- **Corpus sin cambios de clase:** corrida completa con timeout
  de 30 s, misma metodología en ambos binarios: KillerPDF
  93/147/70 y py-pdf 17/22/2, **idéntico por archivo** al binario
  v0.48 (diff de los dos CSV de 351 archivos: vacío). Los 4
  archivos lentos (2404.15506v4, 2501.02868v1, GeoTopo,
  GeoTopo-komprimiert) caen por timeout en la corrida cargada en
  ambos binarios y re-corridos solos convierten como AVISOS
  (rc = 2; 108 s, 33 s, 56 s, 63 s con el binario nuevo): ajustado
  queda KillerPDF 93/149/68 y py-pdf 17/24/0. La diferencia
  frente a la referencia histórica 92/150/68 y 15/26/0 (1 + 2
  archivos AVISOS→OK) ya existe en el binario v0.48: no es un
  cambio de este trabajo (ver INFORME.md de W6; el conversor no
  se tocó: `document.xml` sha256 idéntico al de v0.48 en los 4
  documentos).
- **Contenido con el binario nuevo:** Cosmos 31 tablas, 291/291
  imágenes, 99,33 % de palabras (valor v0.48, heredado por la
  identidad de `document.xml`); padrón 740 tablas, 155.433
  palabras; primaria 36 tablas; evolución idéntica a v0.48.
  Tests: 511 lib + 11 bin, 0 fallos.
- **Incidencia de la sesión:** la VM se reinició a mitad de la
  medición (uptime 1 min a las 14:11 UTC); se reanudó la ronda
  «nuevo» (padrón, primaria, evolución) con los mismos .docx
  frescos y los binarios intactos en `target/`.

## Residuales precisos

- La tira gris no se compara cuando el Word la trae en otro sitio
  (p. 1: 42 pt más abajo) o no la trae (p. 2, desbordo): se salta
  y lo cubren las medidas de la zona superior. En p. 1 el aviso
  engañoso de «título sobre el membrete» (44,1% en la primera
  corrida) era el fondo negro desplazado cubriendo la tira del
  PDF; la guarda de alineación (±10 pt) ya lo suprime.
- El detector de renglones partidos (paso corto < 0,90 × paso
  modal, en flotante) está calibrado en el padrón (interlineado
  25 px frente a paso de fila 27–30 px a 100 ppp). Con celdas de
  poco relleno el cociente sube y puede no cazar. Desde v0.47 el
  exceso de pasos solo avisa si `pdftotext` confirma más renglones
  (> +5%): en prosa con interlineados variados (Cosmos: 33 frente
  a 6 en el PDF, con `pdftotext` en −10,7%; primaria: 47 frente a
  7 con −7,0%) los pasos solos eran falsos positivos, y el conteo
  de pasos oscila 12→33 entre renders del mismo docx. El defecto
  real sigue avisando (padrón v0.43: 60 pasos frente a 0 y +9,5%).
- La rejilla de la página 1 no lleva la doble condición de la
  zona superior: en el cuerpo la tinta fina hace que el XOR de
  tinta sea tan sensible al desplazamiento vertical como el gris
  (padrón p. 1, columna NOMBRE: misma cobertura de tinta,
  XOR 20–25% por el desplazamiento). Investigación v0.47 (rejilla
  6×4 + búsqueda de dy por zona en p. 1 de los 3 documentos):
  ningún discriminador barato separa el desplazamiento del
  desorden real — la cobertura de tinta no separa (primaria f1c0:
  desorden real con |Δcob| = 0,004, igual que el desplazamiento
  del padrón), la búsqueda de dy alinea contenido equivocado
  (primaria f1c0–c2: 0,36–0,47 → 0,10–0,19 con dy = +40, en el
  borde del rango, callando desorden real) y en el padrón apenas
  ayuda (f1c1–f4c1: 0,48→0,45, 0,33→0,31, 0,32→0,32, 0,27→0,25:
  el desajuste no es una traslación sino el paso de fila 30 px
  frente a 27 px más el encabezado más abajo) y en Cosmos no
  ayuda nada (la portada está reescalada). Decisión de capacidad:
  sin parte segura en decenas de líneas; queda residual medido
  (11 zonas en el padrón, 21 en Cosmos, 4 en primaria, 5 en
  evolución, corrida fresca v0.47). Actualización v0.48 (W6): la
  rejilla SÍ lleva la doble condición, pero con un dy GLOBAL por
  página, no por zona (ver «Qué cambió en v0.48»): el dy global
  no lo arrastra una cabecera descolocada y por eso no calla el
  desorden local que la búsqueda por zona callaba. Actualización
  v0.49 (W6): la rejilla ya no compara dos páginas distintas: si
  el tamaño de página difiere > 10 %, se señala UNA entrada
  estructural en vez de las zonas (ver «Qué cambió en v0.49»).
  Residual medido con el binario propio, misma sesión
  antes/después: padrón 7 zonas (fila 1 entera + columna NOMBRE
  f2–f4: el paso de fila 30 px frente a 27 px más el encabezado
  más abajo, no una traslación; el afín global (dy, s) explica
  4/11, igual que el dy solo), Cosmos 0 zonas + 1 entrada
  estructural (la p. 1 del PDF es una doble portada en ventana
  CropBox y la del Word solo la contraportada en página cuadrada;
  ningún dy ni escala las empareja), primaria 8 (dy +0: desorden
  local real — solapes de QR/FIRMA/cuadros —, el afín global
  explica 0/8), evolución 0 (dy −16 pt lo explica todo).
- El negro nuevo ya no se mide por su fracción total (v0.47):
  el techo benigno en TODAS las páginas es 5,2% (evolución p. 21)
  y el caso Cosmos p. 34 es 4,7–4,8%, así que la fracción no los
  separa. Ahora decide el negro SÓLIDO (> 1%): Cosmos p. 34
  (docx v0.45) da sólido 3,2% y avisa; con el docx v0.46/v0.47 la
  p. 34 trae negro 0,0% (la figura ya no cae ahí). Evolución
  pp. 15/16/19/21 (4,9–5,2% total) quedan en sólido ≤0,59% y ya
  no avisan. El defecto real sigue avisando (padrón v0.43:
  sólido 9,6–12,9%).
- La banda oscura del padrón v0.43 (negro nuevo 14,7–17,7% en la
  corrida de WF) no se reproduce en los docx v0.43 supervivientes
  (merge, fix y final: negro nuevo ≤2,2% en los renders de 826 y
  de 1.014 páginas). Verificado 2026-12-06: en el docx
  `padron-v043.docx` de `medidas` (826 pp) la banda SÍ se
  reproduce (negro total 14,7% p. 1 y 17,0–17,7% pp. 107–740;
  sólido 9,6% p. 1 y 12,4% pp. 107–740) y el detector sólido
  v0.47 la caza en 8 de 9 páginas muestreadas. La discrepancia
  con los otros docx supervivientes queda sin explicar: puede
  ser otro docx u otro render; el detector dispara por
  construcción (umbral sólido 1%, test con fondo negro) y en
  este archivo hay banda que cazar.
- El 73 de banda de la comparación v0.43 no se reproduce con el
  LibreOffice de esta VM (la tira mide 136–137, como el PDF);
  queda pendiente verificarlo en Word en el teléfono.
- El render de LibreOffice varía entre corridas del mismo docx
  (v0.43: 826 páginas en una corrida, 1.014 en otra; los
  renglones apenas cambian, 91.698 frente a 92.262). Los conteos
  de desajustes se mueven ±1–8 entre corridas por eso; la señal
  estable es por detector, no el total exacto. Si vuelve a
  aparecer, comparar el md5 del PDF renderizado y la fuente que
  LibreOffice sustituye.
- La zona superior supone encabezado repetido. En documentos sin
  membrete repetido (un libro) la comparación por índice de la
  zona superior solo vale si no hay repaginación; el informe avisa
  cuando la hay. El aviso «negro nuevo» mide blanco→negro en la
  zona superior: en el padrón es el fondo del membrete; en un
  libro puede ser cualquier figura oscura colocada en otro sitio.
