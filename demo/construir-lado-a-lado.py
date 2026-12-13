#!/usr/bin/env python3
"""Reconstruye la previsualizacion lado a lado del ejemplo visual.

Lee los renders de pagina del PDF original (3 paginas) y del Word
convertido con Nwish v0.72 en modo fiel, renderizado con WordCraft
(4 paginas), y genera:

- un JPG lado a lado por fila (para revisar a ojo), y
- demo/antes-despues.svg (en el arbol publico): las filas una debajo
  de otra, con las imagenes embebidas en base64 (el push a GitHub es
  solo texto, sin binarios; mantener < ~1 MB).

Los pares se arman POR CONTENIDO, no por numero de pagina, y el
defecto de paginacion se muestra, no se esconde:

- Pagina 1 del original <-> pagina 1 del convertido.
- Pagina 2 del original (formas y fotos) <-> pagina 2 del convertido.
- Desborde: la pagina 3 del convertido, casi vacia (las ultimas
  3 lineas del texto bajo las fotos, 16 palabras), sin pagina
  equivalente en el original; a la izquierda va la explicacion.
- Pagina 3 del original <-> pagina 4 del convertido.

Limite de paginacion conocido en v0.72: el original tiene 3 paginas
y el convertido sale en 4. El ejemplo lo declara tal cual.

Uso:
    python3 construir-lado-a-lado.py [destino-svg]
Sin argumento, el SVG se guarda junto al script; con argumento, en la
ruta dada (por ejemplo, el demo/ del arbol publico).

Lee original-1.png .. original-3.png y convertido-1.png ..
convertido-4.png del mismo directorio que el script.
"""

import base64
import io
import os
import sys
from xml.sax.saxutils import escape

from PIL import Image, ImageDraw, ImageFont

AQUI = os.path.dirname(os.path.abspath(__file__))
# Destino del SVG: argumento opcional; por defecto junto al script.
DESTINO_SVG = sys.argv[1] if len(sys.argv) > 1 else os.path.join(
    AQUI, "antes-despues.svg")

VERSION = "0.72"
W2, H2 = 700, 990  # cada media pagina en el par
BAR = 64            # banda de etiquetas
TITULO = 44         # banda de titulo de cada par
GAP = 16
AZUL_OSCURO = (31, 56, 100)
AZUL = (46, 117, 182)
ROJO = (156, 0, 6)
FONDO_AVISO = (252, 228, 236)

# (titulo, render original o None, render convertido)
PARES = [
    ("Página 1", "original-1.png", "convertido-1.png"),
    ("Página 2 — formas y fotos", "original-2.png", "convertido-2.png"),
    ("Desborde de paginación — página 3 del convertido", None,
     "convertido-3.png"),
    ("Página 3 del original = página 4 del convertido",
     "original-3.png", "convertido-4.png"),
]

SALIDAS_JPG = [
    "antes-despues-pagina-1.jpg",
    "antes-despues-pagina-2.jpg",
    "antes-despues-desborde.jpg",
    "antes-despues-pagina-3.jpg",
]

AVISO = [
    "Sin página equivalente en el",
    "original.",
    "",
    "En el PDF, este texto cierra la",
    "página 2, bajo las fotos. En el",
    "Word convertido ocupa más alto",
    "al renderizar y las últimas",
    "3 líneas (16 palabras) ya no",
    "caben: pasan a una página 3",
    "casi vacía.",
    "",
    "Límite de paginación conocido",
    f"en v{VERSION}: el original tiene",
    "3 páginas y el convertido sale",
    "en 4. Se muestra tal cual, sin",
    "maquillar.",
]


def font(sz):
    try:
        return ImageFont.truetype(
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", sz)
    except Exception:
        return ImageFont.load_default()


def preparar(nombre):
    """Recorta/escala un render a W2 x H2 y lo devuelve como bytes JPEG."""
    ruta = os.path.join(AQUI, nombre)
    im = Image.open(ruta).convert("RGB").resize((W2, H2), Image.LANCZOS)
    buf = io.BytesIO()
    im.save(buf, "JPEG", quality=85)
    return buf.getvalue()


def dibujar_par(fondo, y0, titulo, img_izq, img_der):
    """Dibuja un par lado a lado sobre `fondo` a partir de y0.

    img_izq puede ser None: en su lugar va el panel del aviso.
    """
    d = ImageDraw.Draw(fondo)
    f_tit = font(28)
    f_et = font(26)
    total_w = W2 * 2 + GAP
    d.rectangle([0, y0, total_w, y0 + TITULO], fill=(26, 26, 26))
    d.text((24, y0 + 8), titulo, font=f_tit, fill="white")
    y = y0 + TITULO
    d.rectangle([0, y, W2, y + BAR], fill=AZUL_OSCURO)
    d.rectangle([W2 + GAP, y, total_w, y + BAR], fill=AZUL)
    d.text((24, y + 16), "PDF original (3 páginas)", font=f_et, fill="white")
    d.text((W2 + GAP + 24, y + 16),
           f"Word convertido con Nwish v{VERSION} (4 páginas)",
           font=f_et, fill="white")
    if img_izq is None:
        d.rectangle([0, y + BAR, W2, y + BAR + H2], fill=FONDO_AVISO)
        f_aviso = font(34)
        for i, linea in enumerate(AVISO):
            d.text((40, y + BAR + 60 + i * 52), linea,
                   font=f_aviso, fill=ROJO)
    else:
        fondo.paste(Image.open(io.BytesIO(img_izq)), (0, y + BAR))
    fondo.paste(Image.open(io.BytesIO(img_der)), (W2 + GAP, y + BAR))
    return y + BAR + H2


def main():
    total_w = W2 * 2 + GAP
    alto_par = TITULO + BAR + H2
    alto_total = alto_par * len(PARES) + GAP * (len(PARES) - 1)

    # --- JPG lado a lado (uno por par, para revisar a ojo) ---
    for (titulo, r_orig, r_conv), salida in zip(PARES, SALIDAS_JPG):
        img = Image.new("RGB", (total_w, alto_par), "white")
        dibujar_par(img, 0, titulo,
                    preparar(r_orig) if r_orig else None,
                    preparar(r_conv))
        ruta = os.path.join(AQUI, salida)
        img.save(ruta, quality=88)
        print("JPG guardado:", ruta, f"({os.path.getsize(ruta)} B)")

    # --- SVG con todas las filas (arbol publico) ---
    def b64(b):
        return base64.b64encode(b).decode("ascii")

    partes = [f'<svg xmlns="http://www.w3.org/2000/svg" '
              f'xmlns:xlink="http://www.w3.org/1999/xlink" '
              f'width="{total_w}" height="{alto_total}" '
              f'viewBox="0 0 {total_w} {alto_total}" font-family="sans-serif">']
    y = 0
    for titulo, r_orig, r_conv in PARES:
        partes.append(f'<rect x="0" y="{y}" width="{total_w}" height="{TITULO}" fill="#1A1A1A"/>')
        partes.append(f'<text x="24" y="{y + 31}" font-size="26" font-weight="bold" fill="#FFFFFF">{escape(titulo)}</text>')
        y += TITULO
        partes.append(f'<rect x="0" y="{y}" width="{W2}" height="{BAR}" fill="#1F3864"/>')
        partes.append(f'<rect x="{W2 + GAP}" y="{y}" width="{W2}" height="{BAR}" fill="#2E75B6"/>')
        partes.append(f'<text x="24" y="{y + 41}" font-size="25" font-weight="bold" fill="#FFFFFF">PDF original (3 páginas)</text>')
        partes.append(f'<text x="{W2 + GAP + 24}" y="{y + 41}" font-size="25" font-weight="bold" fill="#FFFFFF">Word convertido con Nwish v{VERSION} (4 páginas)</text>')
        if r_orig is None:
            partes.append(f'<rect x="0" y="{y + BAR}" width="{W2}" height="{H2}" fill="#FCE4EC"/>')
            for i, linea in enumerate(AVISO):
                if linea:
                    partes.append(
                        f'<text x="40" y="{y + BAR + 92 + i * 52}" '
                        f'font-size="34" font-weight="bold" '
                        f'fill="#9C0006">{escape(linea)}</text>')
        else:
            partes.append(f'<image x="0" y="{y + BAR}" width="{W2}" height="{H2}" xlink:href="data:image/jpeg;base64,{b64(preparar(r_orig))}"/>')
        partes.append(f'<image x="{W2 + GAP}" y="{y + BAR}" width="{W2}" height="{H2}" xlink:href="data:image/jpeg;base64,{b64(preparar(r_conv))}"/>')
        y += BAR + H2 + GAP
    partes.append("</svg>")
    svg = "\n".join(partes)
    ruta_svg = DESTINO_SVG
    with open(ruta_svg, "w", encoding="utf-8") as f:
        f.write(svg)
    print("SVG guardado:", ruta_svg, f"({len(svg.encode('utf-8'))} B)")


if __name__ == "__main__":
    main()
