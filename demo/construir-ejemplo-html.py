#!/usr/bin/env python3
"""Genera EJEMPLO.html: pagina de previsualizacion antes/despues del
ejemplo visual de Nwish, con las imagenes EMBEBIDAS en base64.

El push a GitHub por snapshot es solo texto UTF-8, sin binarios: por eso
las imagenes van dentro del HTML. Mantener el total por debajo de ~3 MB.

El documento original tiene 3 paginas; el Word convertido, renderizado
con LibreOffice, sale en 4 paginas (eran 5 hasta la v0.54: el arreglo de
paginacion de la v0.55 quita un salto). Los pares se arman POR CONTENIDO,
no por numero de pagina:
- Pagina 1 del original <-> pagina 1 del convertido.
- Pagina 2 del original (formas y fotos) <-> pagina 2 del convertido
  (formas y fotos: desde la v0.59 las dos caen en la misma pagina;
  la pagina 3 del convertido es solo la cola de 16 palabras).
- Pagina 3 del original <-> pagina 4 del convertido.

Uso:
    python3 construir-ejemplo-html.py [version]
    (por defecto, version 0.49)

Lee original-1..3.jpg y convertido-1..4.jpg del mismo directorio y
escribe EJEMPLO.html.
"""

import base64
import os
import sys

AQUI = os.path.dirname(os.path.abspath(__file__))
VERSION = sys.argv[1] if len(sys.argv) > 1 else "0.49"

IMAGENES = {
    "orig1": "original-1.jpg",
    "orig2": "original-2.jpg",
    "orig3": "original-3.jpg",
    "conv1": "convertido-1.jpg",
    "conv2": "convertido-2.jpg",
    "conv3": "convertido-3.jpg",
    "conv4": "convertido-4.jpg",
}


def b64(nombre):
    ruta = os.path.join(AQUI, nombre)
    with open(ruta, "rb") as f:
        return base64.b64encode(f.read()).decode("ascii")


def main():
    datos = {k: b64(v) for k, v in IMAGENES.items()}

    html = """<!DOCTYPE html>
<html lang="es">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Nwish — Ejemplo visual: del PDF al Word</title>
<style>
  body { font-family: system-ui, -apple-system, "Segoe UI", sans-serif;
         max-width: 1100px; margin: 0 auto; padding: 24px 16px;
         color: #1a1a1a; background: #fff; line-height: 1.5; }
  h1 { font-size: 1.6em; margin-bottom: 0.2em; }
  .insignia { display: inline-block; background: #1F3864; color: #fff;
              font-weight: 700; font-size: 0.9em; padding: 2px 10px;
              border-radius: 999px; }
  .nota { background: #F2F6FC; border-left: 4px solid #2E75B6;
          padding: 10px 14px; margin: 16px 0; }
  .pagina { margin-top: 28px; }
  .pagina h2 { font-size: 1.2em; border-bottom: 2px solid #D9E2F3;
               padding-bottom: 4px; }
  .par { display: grid; grid-template-columns: 1fr 1fr; gap: 16px; }
  @media (max-width: 700px) { .par { grid-template-columns: 1fr; } }
  figure { margin: 0; }
  figcaption { font-weight: 700; margin-bottom: 6px; }
  figcaption .etiqueta-original { color: #1F3864; }
  figcaption .etiqueta-convertido { color: #2E75B6; }
  img { width: 100%; border: 1px solid #ccc; box-shadow: 0 1px 4px #0002; }
  table { border-collapse: collapse; margin: 12px 0; }
  th, td { border: 1px solid #bbb; padding: 4px 10px; text-align: left; }
  th { background: #D9E2F3; }
  footer { margin-top: 28px; font-size: 0.9em; color: #555; }
</style>
</head>
<body>
<h1>Nwish — Ejemplo visual: del PDF al Word</h1>
<p><span class="insignia">v__VERSION__</span></p>
<p>Este es el documento de ejemplo del repositorio: un PDF original de
3 p&aacute;ginas, generado con un script (<code>demo/generar-ejemplo.py</code>),
convertido con el motor Nwish a Word. Abajo, p&aacute;gina por p&aacute;gina,
el <strong>antes</strong> (PDF original) y el <strong>despu&eacute;s</strong>
(Word convertido con Nwish).</p>
<p><strong>Esta p&aacute;gina se actualiza con cada versi&oacute;n del motor</strong>,
con el mismo documento original, para que se vea c&oacute;mo mejora la
conversi&oacute;n versi&oacute;n a versi&oacute;n.</p>
<p>El Word convertido, renderizado con LibreOffice, sale en 4 p&aacute;ginas
(eran 5 hasta la v0.54: el arreglo de paginaci&oacute;n de la v0.55 quita un
salto), asi que los pares se arman
<strong>por contenido</strong>, no por n&uacute;mero de p&aacute;gina.</p>
<div class="nota">
<strong>Medici&oacute;n v__VERSION__:</strong> 738 palabras en el original,
738 en el render del convertido por pdftotext (las 738 est&aacute;n en el
Word y en el render); 2 tablas (la de datos, 6 filas
&times; 4 columnas, las 24 celdas exactas, y la de las fotos, sin
bordes); 3 im&aacute;genes (diagrama y las dos fotos, con sus medidas
originales); 3 formas nativas (rect&aacute;ngulo azul, elipse verde,
l&iacute;nea roja), centradas como en el original, y el texto dentro de
su cuadro, sin encimarse con el p&aacute;rrafo. Aciertos: el pie de la
Figura 1 sale completo; las dos fotos quedan en su sitio, una al lado
de la otra, con su tama&ntilde;o original, y sus pies ya no se
entremezclan; las formas salen centradas y el cuadro de texto ya no se
solapa con el p&aacute;rrafo (v0.53); las formas quedan en la misma
p&aacute;gina que su encabezado (v0.55, antes en la p. 3 con el encabezado
en la p. 2); las formas que abren una p&aacute;gina salen en l&iacute;nea y
se ven (v0.59: en la v0.58 la elipse verde y la l&iacute;nea roja no se
ve&iacute;an en Word porque flotaban ancladas fuera de la p&aacute;gina);
la introducci&oacute;n de &laquo;Im&aacute;genes&raquo; ya no se parte
(v0.59, antes dejaba &laquo;El&raquo; solo en una l&iacute;nea); las dos
fotos quedan en la p. 2 del convertido junto con las formas (v0.59).
En la v0.60 el demo sale id&eacute;ntico al de la v0.59 (mismo document.xml):
lo nuevo son los t&iacute;tulos que ya no se funden con el p&aacute;rrafo siguiente,
los paneles cortos con borde como fondo, el texto dentro de las formas y
las listas multinivel con renumeraci&oacute;n (ver TESTS.md).
Defectos honestos a la vista: (1) el convertido pagina en 4
p&aacute;ginas frente a 3 del original (derrame de 16 palabras en la
p. 3). Nota: la similitud visual que reporta el motor baja a 63,3%
(era 99,2%) porque su modelo de p&aacute;gina va por saltos
expl&iacute;citos y el convertido ya casi no lleva &mdash; el render trae
las 738 palabras y la comparaci&oacute;n por contenido da 98,4%. Todo se
arregla en el c&oacute;digo del motor, no retocando el documento.
</div>
<div class="pagina">
<h2>P&aacute;gina 1</h2>
<div class="par">
<figure>
<figcaption><span class="etiqueta-original">ANTES — PDF original</span></figcaption>
<img src="data:image/jpeg;base64,__ORIG1__" alt="Página 1 del PDF original">
</figure>
<figure>
<figcaption><span class="etiqueta-convertido">DESPU&Eacute;S — Word convertido (Nwish v__VERSION__), p&aacute;g. 1</span></figcaption>
<img src="data:image/jpeg;base64,__CONV1__" alt="Página 1 del Word convertido">
</figure>
</div>
</div>
<div class="pagina">
<h2>P&aacute;gina 2 — formas y fotos</h2>
<div class="par">
<figure>
<figcaption><span class="etiqueta-original">ANTES — PDF original, p&aacute;g. 2</span></figcaption>
<img src="data:image/jpeg;base64,__ORIG2__" alt="Página 2 del PDF original">
</figure>
<figure>
<figcaption><span class="etiqueta-convertido">DESPU&Eacute;S — Word convertido, p&aacute;g. 2 (formas)</span></figcaption>
<img src="data:image/jpeg;base64,__CONV2__" alt="Formas en el Word convertido">
</figure>
</div>
<div class="par" style="margin-top:16px">
<figure>
<figcaption><span class="etiqueta-original">ANTES — PDF original, p&aacute;g. 2 (fotos)</span></figcaption>
<img src="data:image/jpeg;base64,__ORIG2__" alt="Fotos en el PDF original">
</figure>
<figure>
<figcaption><span class="etiqueta-convertido">DESPU&Eacute;S — Word convertido, p&aacute;g. 2 (fotos)</span></figcaption>
<img src="data:image/jpeg;base64,__CONV3__" alt="Fotos en el Word convertido">
</figure>
</div>
</div>
<div class="pagina">
<h2>P&aacute;gina 3</h2>
<div class="par">
<figure>
<figcaption><span class="etiqueta-original">ANTES — PDF original</span></figcaption>
<img src="data:image/jpeg;base64,__ORIG3__" alt="Página 3 del PDF original">
</figure>
<figure>
<figcaption><span class="etiqueta-convertido">DESPU&Eacute;S — Word convertido (Nwish v__VERSION__), p&aacute;g. 4</span></figcaption>
<img src="data:image/jpeg;base64,__CONV4__" alt="Página 4 del Word convertido">
</figure>
</div>
</div>
<footer>
Documento original: <code>demo/generar-ejemplo.py</code> (con
<code>demo/generar-diagrama.py</code> para la figura; las dos fotos son
del autor y van en la carpeta <code>fotos/</code> junto al script, no
forman parte del repositorio). Contenido 100% original, sin datos
personales ni material con copyright.
</footer>
</body>
</html>
"""
    html = (
        html.replace("__VERSION__", VERSION)
        .replace("__ORIG1__", datos["orig1"])
        .replace("__ORIG2__", datos["orig2"])
        .replace("__ORIG3__", datos["orig3"])
        .replace("__CONV1__", datos["conv1"])
        .replace("__CONV2__", datos["conv2"])
        .replace("__CONV3__", datos["conv3"])
        .replace("__CONV4__", datos["conv4"])
    )
    salida = os.path.join(AQUI, "EJEMPLO.html")
    with open(salida, "w", encoding="utf-8") as f:
        f.write(html)
    print("HTML guardado:", salida, f"({os.path.getsize(salida)} B)")


if __name__ == "__main__":
    main()
