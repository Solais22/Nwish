#!/usr/bin/env python3
"""Genera base.pdf: PDF pequeño sin cifrar con texto + imagen + tabla.

Es el documento base del que salen todos los fixtures cifrados de
v0.44 (prueba/fixtures-aes256/). Se escribe a mano, sin dependencias,
para que el contenido sea determinista y auditable: una página con
un título, un párrafo, una tabla 2x2 dibujada con líneas y texto, y
una imagen RGB 8x8. /Info trae /Title y /Author (cadenas en un
diccionario, para que el cifrado de cadenas también se ejercite).

Uso: python3 generar_base.py [salida.pdf]
"""
import struct
import sys
import zlib

SALIDA = sys.argv[1] if len(sys.argv) > 1 else "base.pdf"

# Imagen 8x8 RGB: damero rojo/azul.
pix = bytearray()
for y in range(8):
    for x in range(8):
        if (x + y) % 2 == 0:
            pix += bytes((200, 30, 30))
        else:
            pix += bytes((30, 60, 200))
img_datos = zlib.compress(bytes(pix))

# Contenido de la página: título, párrafo, tabla 2x2 con líneas.
lineas = []
lineas.append("BT /F1 20 Tf 72 740 Td (Prueba AES-256 Nwish) Tj ET")
lineas.append("BT /F1 12 Tf 72 710 Td (Texto de prueba para el cifrado AES-256.) Tj ET")
lineas.append("BT /F1 12 Tf 72 690 Td (Segunda linea del documento base.) Tj ET")
# Tabla 2x2: rectángulo exterior + separadores, celdas con texto.
# Filas: y 560-600 y 520-560; columnas: x 72-252 y 252-432.
lineas.append("1 w 72 520 360 80 re S")
lineas.append("72 560 m 432 560 l S")
lineas.append("252 520 m 252 600 l S")
lineas.append("BT /F1 12 Tf 80 578 Td (Celda A1) Tj ET")
lineas.append("BT /F1 12 Tf 260 578 Td (Celda B1) Tj ET")
lineas.append("BT /F1 12 Tf 80 538 Td (Celda A2) Tj ET")
lineas.append("BT /F1 12 Tf 260 538 Td (Celda B2) Tj ET")
# Imagen colocada abajo.
lineas.append("q 100 0 0 100 72 380 cm /Im1 Do Q")
contenido = ("\n".join(lineas) + "\n").encode("latin-1")

objetos = {}
objetos[1] = b"<< /Type /Catalog /Pages 2 0 R /Metadata 8 0 R >>"
objetos[2] = b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"
objetos[3] = (
    b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
    b"/Resources << /Font << /F1 4 0 R >> /XObject << /Im1 5 0 R >> >> "
    b"/Contents 6 0 R >>"
)
objetos[4] = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
objetos[5] = (
    b"<< /Type /XObject /Subtype /Image /Width 8 /Height 8 "
    b"/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode "
    b"/Length " + str(len(img_datos)).encode() + b" >>\nstream\n"
    + img_datos + b"\nendstream"
)
objetos[6] = (
    b"<< /Length " + str(len(contenido)).encode() + b" >>\nstream\n"
    + contenido + b"\nendstream"
)
objetos[7] = b"<< /Title (Prueba AES-256 Nwish) /Author (Nwish) >>"
# Stream de metadatos XMP (para el fixture con --cleartext-metadata:
# ese stream queda SIN cifrar aunque el resto del archivo sí lo esté).
xmp = (
    b'<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>\n'
    b'<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF '
    b'xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">'
    b'<rdf:Description rdf:about=""/></rdf:RDF></x:xmpmeta>\n'
)
objetos[8] = (
    b"<< /Type /Metadata /Subtype /XML /Length " + str(len(xmp)).encode()
    + b" >>\nstream\n" + xmp + b"\nendstream"
)

salida = bytearray(b"%PDF-1.7\n")
offsets = {}
for num in sorted(objetos):
    offsets[num] = len(salida)
    salida += str(num).encode() + b" 0 obj\n" + objetos[num] + b"\nendobj\n"
xref_pos = len(salida)
n = max(objetos) + 1
salida += b"xref\n0 " + str(n).encode() + b"\n"
salida += b"0000000000 65535 f \n"
for num in range(1, n):
    salida += ("%010d 00000 n \n" % offsets[num]).encode()
salida += (
    b"trailer\n<< /Size " + str(n).encode()
    + b" /Root 1 0 R /Info 7 0 R >>\nstartxref\n"
    + str(xref_pos).encode() + b"\n%%EOF\n"
)
with open(SALIDA, "wb") as f:
    f.write(salida)
print("escrito", SALIDA, len(salida), "bytes")
