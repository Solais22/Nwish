#!/usr/bin/env python3
"""Genera EJEMPLO.html: pagina de previsualizacion antes/despues del
ejemplo visual de Nwish, con las imagenes EMBEBIDAS en base64.

El push a GitHub por snapshot es solo texto UTF-8, sin binarios: por eso
las imagenes van dentro del HTML. Mantener el total por debajo de ~3 MB.

El documento original tiene 3 paginas; el Word convertido con Nwish
v0.72 en modo fiel, renderizado con WordCraft (el visor de prueba del
proyecto), sale en 4 paginas. Es un limite de paginacion conocido y
esta pagina lo muestra tal cual, sin maquillar: los pares se arman
POR CONTENIDO, no por numero de pagina, y la pagina 3 del convertido
(casi vacia: las ultimas 3 lineas del texto bajo las fotos, 16
palabras) se ensena en su propia seccion de desborde.

- Pagina 1 del original <-> pagina 1 del convertido.
- Pagina 2 del original (formas y fotos) <-> pagina 2 del convertido.
- Desborde: pagina 3 del convertido, sin equivalente en el original.
- Pagina 3 del original <-> pagina 4 del convertido.

Uso:
    python3 construir-ejemplo-html.py [version]
    (por defecto, version 0.72)

Lee original-1.png .. original-3.png y convertido-1.png ..
convertido-4.png del mismo directorio y escribe EJEMPLO.html junto
al script. Las imagenes se reescalan a 900 px de ancho en JPEG para
que el HTML no pese demasiado.
"""

import base64
import io
import os
import sys

from PIL import Image

AQUI = os.path.dirname(os.path.abspath(__file__))
VERSION = sys.argv[1] if len(sys.argv) > 1 else "0.72"

IMAGENES = {
    "orig1": "original-1.png",
    "orig2": "original-2.png",
    "orig3": "original-3.png",
    "conv1": "convertido-1.png",
    "conv2": "convertido-2.png",
    "conv3": "convertido-3.png",
    "conv4": "convertido-4.png",
}

ANCHO = 900


def b64(nombre):
    ruta = os.path.join(AQUI, nombre)
    im = Image.open(ruta).convert("RGB")
    if im.width > ANCHO:
        alto = round(im.height * ANCHO / im.width)
        im = im.resize((ANCHO, alto), Image.LANCZOS)
    buf = io.BytesIO()
    im.save(buf, "JPEG", quality=82)
    return base64.b64encode(buf.getvalue()).decode("ascii")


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
  .aviso { background: #FCE4EC; border-left: 4px solid #9C0006;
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
  footer { margin-top: 28px; font-size: 0.9em; color: #555; }
</style>
</head>
<body>
<h1>Nwish — Ejemplo visual: del PDF al Word</h1>
<p><span class="insignia">v__VERSION__</span></p>
<p>Este es el documento de ejemplo del repositorio: un PDF original de
3 p&aacute;ginas, generado con un script (<code>demo/generar-ejemplo.py</code>),
convertido con el motor Nwish v__VERSION__ en modo fiel (&laquo;Fiel al
PDF&raquo;) a Word. Abajo, p&aacute;gina por p&aacute;gina, el
<strong>antes</strong> (PDF original) y el <strong>despu&eacute;s</strong>
(Word convertido, renderizado con WordCraft, el visor de prueba del
proyecto).</p>
<p><strong>Esta p&aacute;gina se actualiza con cada versi&oacute;n del motor</strong>,
con el mismo documento original y renders nuevos de esa versi&oacute;n,
para que se vea c&oacute;mo mejora la conversi&oacute;n versi&oacute;n a
versi&oacute;n.</p>
<div class="aviso">
<strong>L&iacute;mite de paginaci&oacute;n conocido:</strong> el original
tiene 3 p&aacute;ginas y el convertido de la v__VERSION__ sale en
<strong>4 p&aacute;ginas</strong>. El texto bajo las fotos de la
p&aacute;gina 2 ocupa m&aacute;s alto al renderizar que en el original y
sus &uacute;ltimas 3 l&iacute;neas (16 palabras) ya no caben: pasan a una
p&aacute;gina 3 casi vac&iacute;a, y la p&aacute;gina 3 del original se
convierte en la p&aacute;gina 4 del Word. Por eso los pares de abajo se
arman <strong>por contenido</strong>, no por n&uacute;mero de
p&aacute;gina, y la p&aacute;gina del desborde se ense&ntilde;a en su
propia secci&oacute;n, tal cual sale, sin maquillar.
</div>
<div class="nota">
<strong>Medici&oacute;n v__VERSION__:</strong> 738 palabras en el PDF
original y 738 en el render del convertido (326 + 168 + 16 + 228 por
p&aacute;gina, contadas con pdftotext sobre el render de WordCraft: no
se pierde ni se inventa texto); 2 tablas; 3 im&aacute;genes (el diagrama
y las dos fotos, con sus medidas originales); 3 formas nativas de Word
(rect&aacute;ngulo azul, elipse verde y l&iacute;nea roja) y 1 cuadro de
texto con su texto dentro. La verificaci&oacute;n interna del motor
(VERA, 3 pasadas sobre el plano declarado) reporta 0 ajustes, 0 huecos
y 0 desviaciones de contenci&oacute;n; aun as&iacute;, la paginaci&oacute;n
renderizada no coincide con la del original, que es el defecto de arriba.
Defectos honestos a la vista, adem&aacute;s del desborde: (1) la lista
final de pasos sale numerada 5-6-7 en vez de 1-2-3 (contin&uacute;a la
numeraci&oacute;n de una lista anterior); (2) el pie de la Figura 2 se
parte con un hueco (&laquo;el / sol entre las nubes&raquo;); (3) la lista
de &laquo;C&oacute;mo funciona&raquo; de la p&aacute;gina 1 queda
desplazada hacia el centro frente al original. Todo se arregla en el
c&oacute;digo del motor, no retocando el documento.
</div>
<div class="pagina">
<h2>P&aacute;gina 1</h2>
<div class="par">
<figure>
<figcaption><span class="etiqueta-original">ANTES — PDF original, p&aacute;g. 1</span></figcaption>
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
<figcaption><span class="etiqueta-convertido">DESPU&Eacute;S — Word convertido (Nwish v__VERSION__), p&aacute;g. 2</span></figcaption>
<img src="data:image/jpeg;base64,__CONV2__" alt="Página 2 del Word convertido: formas y fotos">
</figure>
</div>
</div>
<div class="pagina">
<h2>Desborde de paginaci&oacute;n — p&aacute;gina 3 del convertido</h2>
<div class="par">
<div class="aviso">
<p><strong>Sin p&aacute;gina equivalente en el original.</strong> En el
PDF, este texto cierra la p&aacute;gina 2, bajo las fotos. En el Word
convertido las &uacute;ltimas 3 l&iacute;neas (16 palabras) no caben en
la p&aacute;gina 2 y pasan a esta p&aacute;gina 3 casi vac&iacute;a.
Es el l&iacute;mite de paginaci&oacute;n conocido de la
v__VERSION__: 3 p&aacute;ginas en el original, 4 en el convertido.</p>
</div>
<figure>
<figcaption><span class="etiqueta-convertido">DESPU&Eacute;S — Word convertido (Nwish v__VERSION__), p&aacute;g. 3 (desborde)</span></figcaption>
<img src="data:image/jpeg;base64,__CONV3__" alt="Página 3 del Word convertido, casi vacía: solo las tres líneas desbordadas">
</figure>
</div>
</div>
<div class="pagina">
<h2>P&aacute;gina 3 del original = p&aacute;gina 4 del convertido</h2>
<div class="par">
<figure>
<figcaption><span class="etiqueta-original">ANTES — PDF original, p&aacute;g. 3</span></figcaption>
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
personales ni material con copyright. Renders del convertido: WordCraft
0.20.1 sobre el .docx de Nwish v__VERSION__ en modo fiel.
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
