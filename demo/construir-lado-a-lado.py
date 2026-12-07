#!/usr/bin/env python3
"""Reconstruye las previsualizaciones lado a lado del ejemplo visual.

Lee los renders de alta resolucion (150 dpi, ~1241 px) del PDF original
y del Word convertido (render LibreOffice) y genera:

- antes-despues-lado-a-lado.jpg: par de la pagina 1 (original | convertido)
- antes-despues-formas-lado-a-lado.jpg: par de la pagina de formas
  (original p. 2 | convertido p. 3, donde cayeron las formas)
- antes-despues-fotos-lado-a-lado.jpg: par de la pagina de las fotos
  (original p. 2 | convertido p. 4, donde quedaron las dos fotos)
- demo/antes-despues.svg (en el arbol publico): las tres comparaciones
  lado a lado, una debajo de otra, con las imagenes embebidas en base64
  (el push a GitHub es solo texto, sin binarios; mantener < ~1 MB).

Uso:
    python3 construir-lado-a-lado.py [destino-svg]
Sin argumento, el SVG se guarda junto al script; con argumento, en la
ruta dada (por ejemplo, el demo/ del arbol publico).
"""

import base64
import io
import os
import sys

from PIL import Image, ImageDraw, ImageFont

AQUI = os.path.dirname(os.path.abspath(__file__))
# Destino del SVG: argumento opcional; por defecto junto al script.
DESTINO_SVG = sys.argv[1] if len(sys.argv) > 1 else os.path.join(
    AQUI, "antes-despues.svg")

W2, H2 = 700, 990  # cada media pagina en el par
BAR = 64            # banda de etiquetas
TITULO = 44         # banda de titulo de cada par
GAP = 16
AZUL_OSCURO = (31, 56, 100)
AZUL = (46, 117, 182)

PARES = [
    ("Página 1", "/tmp/r150-orig-1.jpg", "/tmp/r150-conv-1.jpg"),
    ("Página 2 — formas", "/tmp/r150-orig-2.jpg", "/tmp/r150-conv-3.jpg"),
    ("Página 2 — fotos", "/tmp/r150-orig-2.jpg", "/tmp/r150-conv-4.jpg"),
]

SALIDAS_JPG = [
    "antes-despues-lado-a-lado.jpg",
    "antes-despues-formas-lado-a-lado.jpg",
    "antes-despues-fotos-lado-a-lado.jpg",
]


def font(sz):
    try:
        return ImageFont.truetype(
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", sz)
    except Exception:
        return ImageFont.load_default()


def preparar(ruta):
    """Recorta/escala un render a W2 x H2 y lo devuelve como bytes JPEG."""
    im = Image.open(ruta).convert("RGB").resize((W2, H2), Image.LANCZOS)
    buf = io.BytesIO()
    im.save(buf, "JPEG", quality=85)
    return buf.getvalue()


def dibujar_par(fondo, y0, titulo, img_izq, img_der, etiquetas=True):
    """Dibuja un par lado a lado sobre `fondo` a partir de y0."""
    d = ImageDraw.Draw(fondo)
    f_tit = font(28)
    f_et = font(30)
    total_w = W2 * 2 + GAP
    d.rectangle([0, y0, total_w, y0 + TITULO], fill=(26, 26, 26))
    d.text((24, y0 + 8), titulo, font=f_tit, fill="white")
    y = y0 + TITULO
    d.rectangle([0, y, W2, y + BAR], fill=AZUL_OSCURO)
    d.rectangle([W2 + GAP, y, total_w, y + BAR], fill=AZUL)
    d.text((24, y + 16), "PDF original", font=f_et, fill="white")
    d.text((W2 + GAP + 24, y + 16), "Word convertido con Nwish v0.49",
           font=f_et, fill="white")
    fondo.paste(Image.open(io.BytesIO(img_izq)), (0, y + BAR))
    fondo.paste(Image.open(io.BytesIO(img_der)), (W2 + GAP, y + BAR))
    return y + BAR + H2


def main():
    total_w = W2 * 2 + GAP
    alto_par = TITULO + BAR + H2
    alto_total = alto_par * len(PARES) + GAP * (len(PARES) - 1)

    # --- JPG lado a lado (uno por par, para el chat) ---
    for (titulo, r_orig, r_conv), salida in zip(PARES, SALIDAS_JPG):
        img = Image.new("RGB", (total_w, alto_par), "white")
        dibujar_par(img, 0, titulo, preparar(r_orig), preparar(r_conv))
        ruta = os.path.join(AQUI, salida)
        img.save(ruta, quality=88)
        print("JPG guardado:", ruta, f"({os.path.getsize(ruta)} B)")

    # --- SVG con los dos pares (arbol publico) ---
    def b64(b):
        return base64.b64encode(b).decode("ascii")

    partes = [f'<svg xmlns="http://www.w3.org/2000/svg" '
              f'xmlns:xlink="http://www.w3.org/1999/xlink" '
              f'width="{total_w}" height="{alto_total}" '
              f'viewBox="0 0 {total_w} {alto_total}" font-family="sans-serif">']
    y = 0
    for titulo, r_orig, r_conv in PARES:
        partes.append(f'<rect x="0" y="{y}" width="{total_w}" height="{TITULO}" fill="#1A1A1A"/>')
        partes.append(f'<text x="24" y="{y + 31}" font-size="26" font-weight="bold" fill="#FFFFFF">{titulo}</text>')
        y += TITULO
        partes.append(f'<rect x="0" y="{y}" width="{W2}" height="{BAR}" fill="#1F3864"/>')
        partes.append(f'<rect x="{W2 + GAP}" y="{y}" width="{W2}" height="{BAR}" fill="#2E75B6"/>')
        partes.append(f'<text x="24" y="{y + 41}" font-size="28" font-weight="bold" fill="#FFFFFF">PDF original</text>')
        partes.append(f'<text x="{W2 + GAP + 24}" y="{y + 41}" font-size="28" font-weight="bold" fill="#FFFFFF">Word convertido con Nwish v0.49</text>')
        partes.append(f'<image x="0" y="{y + BAR}" width="{W2}" height="{H2}" xlink:href="data:image/jpeg;base64,{b64(preparar(r_orig))}"/>')
        partes.append(f'<image x="{W2 + GAP}" y="{y + BAR}" width="{W2}" height="{H2}" xlink:href="data:image/jpeg;base64,{b64(preparar(r_conv))}"/>')
        y += BAR + H2 + GAP
    partes.append("</svg>")
    svg = "\n".join(partes)
    ruta_svg = DESTINO_SVG
    with open(ruta_svg, "w", encoding="utf-8") as f:
        f.write(svg)
    print("SVG guardado:", ruta_svg, f"({len(svg)} B)")


if __name__ == "__main__":
    main()
