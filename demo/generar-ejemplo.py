#!/usr/bin/env python3
"""Generador del documento de ejemplo visual para el repositorio de Nwish.

Crea un documento original en español (3 paginas A4) sobre el propio motor
Nwish, con encabezados, negritas y cursivas, una tabla real, una figura
(diagrama del flujo PDF -> Word, generado con generar-diagrama.py), cuatro
formas vectoriales (rectangulo, elipse, linea y cuadro de texto) y dos
fotografias reales de un atardecer en la playa, una en vertical y otra en
horizontal, colocadas una al lado de la otra con su pie y su texto
acomodado junto a ellas. Las fotos son del autor y van en la carpeta
fotos/ junto al script (no forman parte del repositorio publico: ahi el
script avisa que faltan y explica como ponerlas).

Las formas se agregan con XML DrawingML crudo (wps:wsp con prstGeom),
porque python-docx no trae autoformas directas. LibreOffice las
convierte a formas vectoriales en el PDF.

Salida: nwish-ejemplo.docx y, con LibreOffice, nwish-ejemplo.pdf
(el PDF es el ORIGINAL que luego convierte el motor).

100% contenido original: no usa ningun documento de prueba, ningun dato
personal y ningun material con copyright. Para regenerarlo en una version
futura del motor basta con correr este script de nuevo.

Uso:
    python3 generar-ejemplo.py
"""

import os
import subprocess
import sys

from docx import Document
from docx.enum.text import WD_ALIGN_PARAGRAPH
from docx.oxml.ns import qn
from docx.oxml import OxmlElement, parse_xml
from docx.shared import Cm, Pt, RGBColor

AQUI = os.path.dirname(os.path.abspath(__file__))
DIAGRAMA = os.path.join(AQUI, "diagrama-flujo.png")
FOTOS_DIR = os.path.join(AQUI, "fotos")
FOTO_VERTICAL = os.path.join(FOTOS_DIR, "foto-playa-vertical.jpg")
FOTO_HORIZONTAL = os.path.join(FOTOS_DIR, "foto-playa-horizontal.jpg")
DOCX = os.path.join(AQUI, "nwish-ejemplo.docx")
PDF = os.path.join(AQUI, "nwish-ejemplo.pdf")

AZUL = RGBColor(0x1F, 0x38, 0x64)

# Espacios de nombres para el XML DrawingML de las formas.
NS_FORMAS = (
    'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" '
    'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" '
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
    'xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"'
)


def reiniciar_numeracion(doc, parrafo):
    """Hace que una lista numerada vuelva a empezar en 1.

    python-docx continua la numeracion entre listas con el mismo estilo.
    La numeracion viene del ESTILO (no de un numPr directo en el parrafo),
    asi que aqui se crea una instancia de numeracion nueva con inicio en 1
    y se le pone un numPr directo al parrafo (los siguientes de la misma
    lista la heredan, porque comparten la instancia).
    """
    estilo = doc.styles["List Number"]._element
    numPr_estilo = estilo.find(qn("w:pPr") + "/" + qn("w:numPr"))
    if numPr_estilo is None:
        numPr_estilo = estilo.find(".//" + qn("w:numPr"))
    if numPr_estilo is None:
        return
    numId_viejo = int(
        numPr_estilo.find(qn("w:numId")).get(qn("w:val"))
    )
    numeracion = doc.part.numbering_part._element
    abstract_id = None
    max_num_id = 0
    for num in numeracion.findall(qn("w:num")):
        num_id = int(num.get(qn("w:numId")))
        max_num_id = max(max_num_id, num_id)
        if num_id == numId_viejo:
            abstract_id = int(num.find(qn("w:abstractNumId")).get(qn("w:val")))
    if abstract_id is None:
        return
    nuevo_id = max_num_id + 1
    nuevo_num = OxmlElement("w:num")
    nuevo_num.set(qn("w:numId"), str(nuevo_id))
    abs_el = OxmlElement("w:abstractNumId")
    abs_el.set(qn("w:val"), str(abstract_id))
    nuevo_num.append(abs_el)
    override = OxmlElement("w:lvlOverride")
    override.set(qn("w:ilvl"), "0")
    inicio = OxmlElement("w:startOverride")
    inicio.set(qn("w:val"), "1")
    override.append(inicio)
    nuevo_num.append(override)
    numeracion.append(nuevo_num)
    # numPr directo en el parrafo (vence al del estilo)
    _poner_num_id(parrafo, nuevo_id)
    return nuevo_id


def _poner_num_id(parrafo, num_id):
    """Pone un numPr directo en el parrafo apuntando a la instancia dada."""
    pPr = parrafo._p.get_or_add_pPr()
    numPr = OxmlElement("w:numPr")
    ilvl = OxmlElement("w:ilvl")
    ilvl.set(qn("w:val"), "0")
    numPr.append(ilvl)
    numId_el = OxmlElement("w:numId")
    numId_el.set(qn("w:val"), str(num_id))
    numPr.append(numId_el)
    pPr.append(numPr)


def parrafo(doc, texto, estilo=None, negritas=(), cursivas=(), tamano=None,
            espacio_despues=6, alineacion=None):
    """Agrega un parrafo; las palabras en `negritas`/`cursivas` se marcan
    como runs con ese formato (coincidencia por palabra exacta)."""
    p = doc.add_paragraph(style=estilo)
    p.paragraph_format.space_after = Pt(espacio_despues)
    if alineacion is not None:
        p.alignment = alineacion
    for palabra in texto.split(" "):
        run = p.add_run(palabra + " ")
        run.bold = palabra.strip(".,;:()") in negritas
        run.italic = palabra.strip(".,;:()") in cursivas
        if tamano is not None:
            run.font.size = Pt(tamano)
    return p


def agregar_forma(doc, docpr_id, nombre, prst, cx, cy, relleno=None,
                  borde="1F3864", ancho_linea=19050, texto=None):
    """Agrega una forma vectorial (DrawingML wps:wsp) en su propio parrafo
    centrado. `cx`/`cy` en EMU (1 cm = 360000). `relleno=None` = sin relleno.
    `texto` pone texto dentro de la forma (cuadro de texto)."""
    if relleno is None:
        relleno_xml = "<a:noFill/>"
    else:
        relleno_xml = f'<a:solidFill><a:srgbClr val="{relleno}"/></a:solidFill>'
    txbx_xml = ""
    cnv_extra = ""
    if texto is not None:
        cnv_extra = ' txBox="1"'
        txbx_xml = (
            "<wps:txbx><w:txbxContent>"
            "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr>"
            "<w:r><w:rPr><w:sz w:val=\"22\"/><w:color w:val=\"1F3864\"/>"
            "<w:b/></w:rPr>"
            f"<w:t>{texto}</w:t></w:r></w:p>"
            "</w:txbxContent></wps:txbx>"
        )
    xml = (
        f"<w:p {NS_FORMAS}>"
        "<w:pPr><w:jc w:val=\"center\"/></w:pPr>"
        "<w:r><w:drawing>"
        f"<wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">"
        f"<wp:extent cx=\"{cx}\" cy=\"{cy}\"/>"
        "<wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>"
        f"<wp:docPr id=\"{docpr_id}\" name=\"{nombre}\"/>"
        "<wp:cNvGraphicFramePr/>"
        "<a:graphic><a:graphicData "
        "uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">"
        "<wps:wsp>"
        f"<wps:cNvSpPr{cnv_extra}/>"
        "<wps:spPr>"
        f"<a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>"
        f"<a:prstGeom prst=\"{prst}\"><a:avLst/></a:prstGeom>"
        f"{relleno_xml}"
        f"<a:ln w=\"{ancho_linea}\"><a:solidFill>"
        f"<a:srgbClr val=\"{borde}\"/></a:solidFill></a:ln>"
        "</wps:spPr>"
        "<wps:style>"
        "<a:lnRef idx=\"2\"><a:schemeClr val=\"accent1\"/></a:lnRef>"
        "<a:fillRef idx=\"1\"><a:schemeClr val=\"accent1\"/></a:fillRef>"
        "<a:effectRef idx=\"0\"><a:schemeClr val=\"accent1\"/></a:effectRef>"
        "<a:fontRef idx=\"minor\"><a:schemeClr val=\"tx1\"/></a:fontRef>"
        "</wps:style>"
        f"{txbx_xml}"
        "</wps:wsp>"
        "</a:graphicData></a:graphic>"
        "</wp:inline>"
        "</w:drawing></w:r>"
        "</w:p>"
    )
    # NO usar body.append: el sectPr es el ultimo hijo del cuerpo y todo
    # lo anadido despues de el queda fuera de la seccion (LibreOffice lo
    # renderiza al final del documento). Se crea un parrafo vacio en el
    # sitio correcto y se sustituye por el parrafo de la forma.
    hueco = doc.add_paragraph()
    hueco._p.addprevious(parse_xml(xml))
    hueco._element.getparent().remove(hueco._element)


def celda_foto(celda, ruta_foto, ancho_cm, pie, texto):
    """Llena una celda de la tabla de fotos: la foto, su pie y un
    parrafo de texto junto a ella. La foto se usa tal cual, solo se
    le ajusta el tamano para que quepa."""
    from docx.enum.table import WD_CELL_VERTICAL_ALIGNMENT
    celda.vertical_alignment = WD_CELL_VERTICAL_ALIGNMENT.TOP
    p = celda.paragraphs[0]
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    p.paragraph_format.space_after = Pt(4)
    p.add_run().add_picture(ruta_foto, width=Cm(ancho_cm))
    pie_p = celda.add_paragraph(pie, style="Caption")
    pie_p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    pie_p.paragraph_format.space_after = Pt(4)
    for run in pie_p.runs:
        run.font.size = Pt(10)
    txt_p = celda.add_paragraph()
    txt_p.paragraph_format.space_after = Pt(2)
    for palabra in texto.split(" "):
        run = txt_p.add_run(palabra + " ")
        run.font.size = Pt(10)


def tabla_sin_bordes(tabla):
    """Quita los bordes visibles de una tabla (queda como maquetacion)."""
    tblPr = tabla._tbl.tblPr
    bordes = OxmlElement("w:tblBorders")
    for nombre in ("top", "left", "bottom", "right", "insideH", "insideV"):
        el = OxmlElement(f"w:{nombre}")
        el.set(qn("w:val"), "none")
        el.set(qn("w:sz"), "0")
        el.set(qn("w:space"), "0")
        el.set(qn("w:color"), "auto")
        bordes.append(el)
    tblPr.append(bordes)


def main():
    if not os.path.exists(DIAGRAMA):
        print("Falta el diagrama; corre primero generar-diagrama.py")
        sys.exit(1)
    for ruta, nombre in ((FOTO_VERTICAL, "foto-playa-vertical.jpg"),
                         (FOTO_HORIZONTAL, "foto-playa-horizontal.jpg")):
        if not os.path.exists(ruta):
            print(f"Falta la foto {nombre} en la carpeta fotos/ junto al "
                  "script. Son fotografias del autor y no forman parte "
                  "del repositorio: ponlas ahi para regenerar el ejemplo.")
            sys.exit(1)

    doc = Document()

    # --- Pagina A4, margenes estrechos ---
    seccion = doc.sections[0]
    seccion.page_width = Cm(21.0)
    seccion.page_height = Cm(29.7)
    seccion.top_margin = Cm(1.8)
    seccion.bottom_margin = Cm(1.8)
    seccion.left_margin = Cm(2.0)
    seccion.right_margin = Cm(2.0)

    # --- Estilos base ---
    normal = doc.styles["Normal"]
    normal.font.name = "Calibri"
    normal.font.size = Pt(11)
    normal.paragraph_format.space_after = Pt(6)
    for nombre, tamano, color in (("Heading 1", 20, AZUL), ("Heading 2", 14, AZUL)):
        est = doc.styles[nombre]
        est.font.name = "Calibri"
        est.font.size = Pt(tamano)
        est.font.color.rgb = color
        est.font.bold = True

    # ================= PAGINA 1 =================
    titulo = doc.add_heading("Nwish — del PDF al Word, sin perder nada", level=1)
    titulo.alignment = WD_ALIGN_PARAGRAPH.CENTER

    parrafo(
        doc,
        "Nwish es un motor escrito en Rust que convierte documentos PDF a "
        "Word y Word a PDF sin depender de internet ni de servicios externos. "
        "Todo el trabajo ocurre en el equipo del usuario: el documento entra, "
        "se lee, se reconstruye y sale como un archivo .docx editable.",
        negritas=("Nwish", "Rust"),
        cursivas=("sin",),
    )
    parrafo(
        doc,
        "La regla que manda en el motor es sencilla: la fidelidad va antes "
        "que la velocidad. Rust ya da la velocidad; el esfuerzo se gasta en "
        "que el documento convertido diga lo mismo que el original, en el "
        "mismo orden y con la misma estructura.",
        negritas=("fidelidad", "velocidad"),
    )

    doc.add_heading("Cómo funciona", level=2)
    parrafo(doc, "Cada conversión sigue los mismos cuatro pasos, en orden:")
    pasos = [
        "Leer el PDF: se extraen el texto, las tablas, las imágenes y los "
        "colores, con su posición en la página.",
        "Reconstruir el documento: se ordena el contenido en párrafos, "
        "secciones y tablas, como estaba en el original.",
        "Escribir el Word: se genera un .docx real, con estilos, tablas y "
        "figuras, listo para editar.",
        "Verificar el resultado: se compara el contenido convertido con el "
        "original y se reporta qué salió bien y qué no.",
    ]
    for paso in pasos:
        doc.add_paragraph(paso, style="List Number")

    doc.add_heading("Qué convierte", level=2)
    parrafo(
        doc,
        "La tabla siguiente resume lo que el motor traslada de un formato a "
        "otro en la versión actual:",
    )

    datos = [
        ("Elemento", "PDF a Word", "Word a PDF", "Nota"),
        ("Texto", "Sí", "Sí", "Con estilos y formato"),
        ("Tablas", "Sí", "Sí", "Celdas y encabezados"),
        ("Imágenes", "Sí", "Sí", "Se conservan tal cual"),
        ("PDF cifrado", "Sí (AES-256)", "No", "Con contraseña"),
        ("Modos", "Fiel o editable", "—", "A elegir al convertir"),
    ]
    tabla = doc.add_table(rows=len(datos), cols=len(datos[0]))
    tabla.style = "Table Grid"
    for i, fila in enumerate(datos):
        for j, texto in enumerate(fila):
            celda = tabla.cell(i, j)
            celda.text = ""
            p = celda.paragraphs[0]
            run = p.add_run(texto)
            run.font.size = Pt(10)
            if i == 0:
                run.bold = True

    # ================= PAGINA 2 =================
    doc.add_heading("El flujo, en una imagen", level=2)
    parrafo(
        doc,
        "El diagrama muestra el recorrido completo de un documento dentro "
        "del motor, desde que entra como PDF hasta que sale como Word:",
    )
    doc.add_picture(DIAGRAMA, width=Cm(17.0))
    ultimo = doc.paragraphs[-1]
    ultimo.alignment = WD_ALIGN_PARAGRAPH.CENTER
    pie = doc.add_paragraph("Figura 1. Recorrido de un documento por el motor Nwish.",
                            style="Caption")
    pie.alignment = WD_ALIGN_PARAGRAPH.CENTER

    doc.add_heading("Formas", level=2)
    parrafo(
        doc,
        "El motor también convierte formas vectoriales: las dibuja de nuevo "
        "en el Word con su posición, su tamaño y su color. Este documento "
        "trae cuatro: un rectángulo, una elipse, una línea y un cuadro de "
        "texto.",
        negritas=("formas", "cuatro"),
    )
    # 1 cm = 360000 EMU.
    agregar_forma(doc, 10, "Rectángulo azul", "rect",
                  8 * 360000, 3 * 360000, relleno="2E75B6", borde="1F3864")
    agregar_forma(doc, 11, "Elipse verde", "ellipse",
                  5 * 360000, 3 * 360000, relleno="70AD47", borde="385723")
    agregar_forma(doc, 12, "Línea roja", "line",
                  12 * 360000, 36000, relleno=None, borde="C00000",
                  ancho_linea=28575)
    agregar_forma(doc, 13, "Cuadro de texto", "rect",
                  12 * 360000, int(2.5 * 360000), relleno=None,
                  borde="1F3864", ancho_linea=12700,
                  texto="Texto dentro de un cuadro de texto: las formas "
                        "también llevan palabras.")
    parrafo(
        doc,
        "Las cuatro formas son vectores, no imágenes: se pueden mover y "
        "cambiar de tamaño en el Word sin perder calidad.",
        negritas=("vectores",),
    )

    doc.add_heading("Imágenes", level=2)
    parrafo(
        doc,
        "Además de las formas, el documento trae dos fotografías reales de "
        "un atardecer en la playa, una en vertical y otra en horizontal, "
        "colocadas una al lado de la otra con su pie y su texto acomodado "
        "junto a ellas. El motor las traslada al Word como imágenes, con su "
        "tamaño, su posición y el texto junto a cada una.",
        negritas=("fotografías", "al lado"),
    )
    # Las dos fotos a la misma altura (7,5 cm): la vertical mide 5,0 cm de
    # ancho y la horizontal 11,3 cm. Van en una tabla sin bordes, una en
    # cada columna, cada una con su pie y su párrafo al lado.
    tabla_fotos = doc.add_table(rows=1, cols=2)
    tabla_fotos.autofit = False
    tabla_fotos.columns[0].width = Cm(5.5)
    tabla_fotos.columns[1].width = Cm(11.5)
    tabla_sin_bordes(tabla_fotos)
    celda_foto(
        tabla_fotos.cell(0, 0), FOTO_VERTICAL, 5.0,
        "Figura 2. Atardecer en la playa: el sol entre las nubes.",
        "La primera foto se tomó en vertical: el tronco en primer plano "
        "guía la vista hacia el sol, que se asoma entre las nubes. El mar "
        "y la arena ocupan la mitad baja de la imagen.",
    )
    celda_foto(
        tabla_fotos.cell(0, 1), FOTO_HORIZONTAL, 11.3,
        "Figura 3. Tronco retorcido en la arena al atardecer.",
        "La segunda foto se tomó en horizontal: el tronco retorcido ocupa "
        "la izquierda y el sol bajo se refleja en el mar. El motor coloca "
        "cada foto con su pie y su texto al lado.",
    )

    doc.add_heading("Por qué importa", level=2)
    parrafo(
        doc,
        "Muchos convertidores suben el documento a un servidor o dependen de "
        "herramientas de pago. Nwish no: el motor es propio, trabaja sin "
        "conexión y el documento nunca sale del equipo. Eso lo hace útil "
        "para libros, informes y documentos de trabajo.",
        negritas=("propio", "nunca"),
    )
    ventajas = [
        "Funciona sin internet: todo el proceso es local.",
        "Es gratis y de código abierto: cualquiera puede revisarlo.",
        "Respeta el documento: no inventa contenido que no estaba.",
        "Mejora versión a versión: cada entrega se mide y se compara.",
    ]
    for ventaja in ventajas:
        doc.add_paragraph(ventaja, style="List Bullet")

    parrafo(
        doc,
        "Este documento es el ejemplo visual del repositorio: se genera con "
        "un script, se convierte con el motor y la página de ejemplo muestra "
        "el antes y el después. Con cada versión del motor, la misma página "
        "se actualiza y se ve cómo mejora la conversión.",
        negritas=("antes", "después"),
    )

    doc.add_heading("Cómo reproducir este ejemplo", level=2)
    parrafo(
        doc,
        "Cualquiera puede repetir esta conversión con el código del "
        "repositorio. Los pasos son:",
    )
    repro = [
        "Generar el diagrama con generar-diagrama.py, poner las dos fotos "
        "en la carpeta fotos/ y generar el documento con generar-ejemplo.py.",
        "Convertirlo con el motor: nwish pdf-a-word nwish-ejemplo.pdf "
        "nwish-ejemplo.docx.",
        "Abrir el .docx resultante y compararlo con el PDF original, "
        "página por página.",
    ]
    nuevo_id = None
    for i, paso in enumerate(repro):
        p = doc.add_paragraph(paso, style="List Number")
        if i == 0:
            nuevo_id = reiniciar_numeracion(doc, p)
        elif nuevo_id is not None:
            _poner_num_id(p, nuevo_id)
    parrafo(
        doc,
        "El resultado debe verse como el original: mismo texto, misma "
        "tabla, misma figura, mismas imágenes, mismas formas y mismas "
        "listas. Si algo no coincide, es un defecto del motor y se arregla "
        "en el código, nunca retocando el documento a mano.",
        negritas=("nunca",),
    )

    doc.save(DOCX)
    print("DOCX guardado:", DOCX)
    print("Conteo: párrafos=%d tablas=%d imágenes=%d formas=%d" % (
        len(doc.paragraphs), len(doc.tables), len(doc.inline_shapes), 4))

    # --- PDF original con LibreOffice (capa de texto real) ---
    res = subprocess.run(
        ["soffice", "--headless", "--convert-to", "pdf", "--outdir", AQUI, DOCX],
        capture_output=True,
        text=True,
        timeout=180,
    )
    print(res.stdout.strip())
    if res.returncode != 0:
        print(res.stderr, file=sys.stderr)
        sys.exit(1)
    print("PDF guardado:", PDF)


if __name__ == "__main__":
    main()
