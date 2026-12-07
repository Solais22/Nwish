#!/usr/bin/env python3
"""Generador del diagrama de flujo PDF -> Word para el documento de ejemplo.

Dibuja con matplotlib un diagrama sencillo del flujo del motor Nwish.
100% original, sin copiar de ningún lado. Salida: diagrama-flujo.png
"""

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
from matplotlib.patches import FancyBboxPatch, FancyArrowPatch

FIG_W, FIG_H = 10.0, 2.6

PASOS = [
    ("PDF", "documento\noriginal"),
    ("Leer", "texto, tablas\ne imágenes"),
    ("Reconstruir", "orden y\nestructura"),
    ("Escribir", "Word editable\n(.docx)"),
    ("Verificar", "contenido\ncompleto"),
]

AZUL_OSCURO = "#1F3864"
AZUL = "#2E75B6"
AZUL_CLARO = "#D9E2F3"
GRIS = "#404040"


def dibujar(ruta="diagrama-flujo.png"):
    fig, ax = plt.subplots(figsize=(FIG_W, FIG_H), dpi=200)
    ax.set_xlim(0, 10)
    ax.set_ylim(0, 2.6)
    ax.axis("off")

    n = len(PASOS)
    ancho_caja = 1.55
    alto_caja = 1.5
    paso_x = 10.0 / n
    y = 1.15

    for i, (titulo, detalle) in enumerate(PASOS):
        cx = paso_x * i + paso_x / 2
        x0 = cx - ancho_caja / 2
        color = AZUL_OSCURO if i in (0, n - 1) else AZUL
        caja = FancyBboxPatch(
            (x0, y),
            ancho_caja,
            alto_caja,
            boxstyle="round,pad=0.04,rounding_size=0.12",
            facecolor=color,
            edgecolor="none",
        )
        ax.add_patch(caja)
        ax.text(
            cx,
            y + alto_caja - 0.42,
            titulo,
            ha="center",
            va="center",
            fontsize=13,
            fontweight="bold",
            color="white",
        )
        ax.text(
            cx,
            y + 0.55,
            detalle,
            ha="center",
            va="center",
            fontsize=9.5,
            color="white",
        )
        if i < n - 1:
            flecha = FancyArrowPatch(
                (x0 + ancho_caja + 0.02, y + alto_caja / 2),
                (x0 + ancho_caja + paso_x - ancho_caja - 0.02, y + alto_caja / 2),
                arrowstyle="-|>",
                mutation_scale=18,
                linewidth=2.2,
                color=AZUL,
            )
            ax.add_patch(flecha)

    ax.text(
        5.0,
        0.45,
        "El motor no inventa contenido: solo traslada lo que el PDF ya trae.",
        ha="center",
        va="center",
        fontsize=10.5,
        style="italic",
        color=GRIS,
    )

    fig.savefig(ruta, bbox_inches="tight", facecolor="white")
    plt.close(fig)
    print("Diagrama guardado en", ruta)


if __name__ == "__main__":
    dibujar()
