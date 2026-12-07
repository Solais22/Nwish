#!/usr/bin/env python3
"""Genera EJEMPLO.html: pagina de previsualizacion antes/despues del
ejemplo visual de Nwish, con las imagenes EMBEBIDAS en base64.

El push a GitHub por snapshot es solo texto UTF-8, sin binarios: por eso
las imagenes van dentro del HTML. Mantener el total por debajo de ~3 MB.

Uso:
    python3 construir-ejemplo-html.py [version]
    (por defecto, version 0.49)

Lee original-1.jpg, original-2.jpg, convertido-1.jpg y convertido-2.jpg
del mismo directorio y escribe EJEMPLO.html.
"""

import base64
import os
import sys

AQUI = os.path.dirname(os.path.abspath(__file__))
VERSION = sys.argv[1] if len(sys.argv) > 1 else "0.49"

IMAGENES = {
    "orig1": "original-1.jpg",
    "orig2": "original-2.jpg",
    "conv1": "convertido-1.jpg",
    "conv2": "convertido-2.jpg",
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
2 p&aacute;ginas, generado con un script (<code>demo/generar-ejemplo.py</code>),
convertido con el motor Nwish a Word. Abajo, p&aacute;gina por p&aacute;gina,
el <strong>antes</strong> (PDF original) y el <strong>despu&eacute;s</strong>
(Word convertido con Nwish).</p>
<p><strong>Esta p&aacute;gina se actualiza con cada versi&oacute;n del motor</strong>,
con el mismo documento original, para que se vea c&oacute;mo mejora la
conversi&oacute;n versi&oacute;n a versi&oacute;n.</p>
<div class="nota">
<strong>Medici&oacute;n v__VERSION__:</strong> 502 palabras en el original,
501 en el render del convertido; 1 tabla (6 filas &times; 4 columnas,
las 24 celdas exactas); 1 figura (diagrama del flujo); similitud visual
media 98,8% seg&uacute;n el reporte del motor. Defecto honesto a la vista:
el pie de la figura (&laquo;Figura 1&hellip;&raquo;) queda cortado al pie de
la p&aacute;gina 1 en el convertido — el motor lo trat&oacute; como nota al
pie y lo ancl&oacute; en una caja que se sale de la p&aacute;gina. Se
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
<figcaption><span class="etiqueta-convertido">DESPU&Eacute;S — Word convertido (Nwish v__VERSION__)</span></figcaption>
<img src="data:image/jpeg;base64,__CONV1__" alt="Página 1 del Word convertido">
</figure>
</div>
</div>
<div class="pagina">
<h2>P&aacute;gina 2</h2>
<div class="par">
<figure>
<figcaption><span class="etiqueta-original">ANTES — PDF original</span></figcaption>
<img src="data:image/jpeg;base64,__ORIG2__" alt="Página 2 del PDF original">
</figure>
<figure>
<figcaption><span class="etiqueta-convertido">DESPU&Eacute;S — Word convertido (Nwish v__VERSION__)</span></figcaption>
<img src="data:image/jpeg;base64,__CONV2__" alt="Página 2 del Word convertido">
</figure>
</div>
</div>
<footer>
Documento original: <code>demo/generar-ejemplo.py</code> (con
<code>demo/generar-diagrama.py</code> para la figura). Contenido 100%
original, sin datos personales ni material con copyright.
</footer>
</body>
</html>
"""
    html = (
        html.replace("__VERSION__", VERSION)
        .replace("__ORIG1__", datos["orig1"])
        .replace("__ORIG2__", datos["orig2"])
        .replace("__CONV1__", datos["conv1"])
        .replace("__CONV2__", datos["conv2"])
    )
    salida = os.path.join(AQUI, "EJEMPLO.html")
    with open(salida, "w", encoding="utf-8") as f:
        f.write(html)
    print("HTML guardado:", salida, f"({os.path.getsize(salida)} B)")


if __name__ == "__main__":
    main()
