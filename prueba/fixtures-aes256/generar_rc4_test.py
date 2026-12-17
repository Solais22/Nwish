#!/usr/bin/env python3
"""Genera rc4-test.pdf: RC4 (V=2, R=3, 128 bits) con clave de
usuario "test" y propietario "propietario89" (v0.89, R137).

Es el caso de la auditoría v0.86: hasta v0.88 el motor probaba
contraseñas conocidas ("user"/"owner"/"password"/"test") y este
PDF se abría sin pedir la clave. Implementa el manejador estándar
(algoritmos de la especificación PDF) con hashlib MD5 y RC4
propio, sin qpdf. Contraseñas inventadas solo para este fixture.
"""
import hashlib
import struct
from pathlib import Path

PAD = bytes([
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41,
    0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80,
    0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
])
ID0 = bytes(range(16))
P = -3904  # permisos típicos


def rc4(clave: bytes, datos: bytes) -> bytes:
    s = list(range(256))
    j = 0
    for i in range(256):
        j = (j + s[i] + clave[i % len(clave)]) % 256
        s[i], s[j] = s[j], s[i]
    i = j = 0
    salida = bytearray()
    for b in datos:
        i = (i + 1) % 256
        j = (j + s[i]) % 256
        s[i], s[j] = s[j], s[i]
        salida.append(b ^ s[(s[i] + s[j]) % 256])
    return bytes(salida)


def rellenar(pw: bytes) -> bytes:
    return (pw[:32] + PAD)[:32]


def valor_o(usuario: bytes, propietario: bytes) -> bytes:
    dig = hashlib.md5(rellenar(propietario)).digest()
    for _ in range(50):
        dig = hashlib.md5(dig[:16]).digest()
    datos = rellenar(usuario)
    for i in range(20):
        datos = rc4(bytes(b ^ i for b in dig[:16]), datos)
    return datos


def clave_archivo(usuario: bytes, o: bytes) -> bytes:
    dig = hashlib.md5(rellenar(usuario) + o + struct.pack("<i", P) + ID0).digest()
    for _ in range(50):
        dig = hashlib.md5(dig[:16]).digest()
    return dig[:16]


def valor_u(clave: bytes) -> bytes:
    datos = hashlib.md5(PAD + ID0).digest()
    for i in range(20):
        datos = rc4(bytes(b ^ i for b in clave), datos)
    return datos + PAD[:16]


def cifrar_objeto(clave: bytes, num: int, datos: bytes) -> bytes:
    dig = hashlib.md5(clave + num.to_bytes(3, "little") + (0).to_bytes(2, "little")).digest()
    return rc4(dig[:16], datos)


def hexs(b: bytes) -> bytes:
    return b"<" + b.hex().encode() + b">"


def generar(ruta: Path, usuario: bytes, propietario: bytes, texto: str) -> None:
    o = valor_o(usuario, propietario)
    clave = clave_archivo(usuario, o)
    u = valor_u(clave)
    contenido = (
        f"BT /F1 18 Tf 72 720 Td ({texto}) Tj ET\n"
        "BT /F1 12 Tf 72 690 Td (Documento sintetico cifrado RC4 para Nwish v0.89.) Tj ET\n"
    ).encode()
    objetos = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
        b"/Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        None,  # 5: stream cifrado
        b"<< /Title " + hexs(cifrar_objeto(clave, 6, b"Sintetico cifrado Nwish")) +
        b" /Author " + hexs(cifrar_objeto(clave, 6, b"Nwish")) + b" >>",
        b"<< /Filter /Standard /V 2 /R 3 /Length 128 /P " + str(P).encode() +
        b" /O " + hexs(o) + b" /U " + hexs(u) + b" >>",
    ]
    cifrado = cifrar_objeto(clave, 5, contenido)
    objetos[4] = (b"<< /Length " + str(len(cifrado)).encode() + b" >>\nstream\n"
                  + cifrado + b"\nendstream")
    salida = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for i, cuerpo in enumerate(objetos, start=1):
        offsets.append(len(salida))
        salida += f"{i} 0 obj\n".encode() + cuerpo + b"\nendobj\n"
    xref = len(salida)
    salida += f"xref\n0 {len(objetos) + 1}\n".encode()
    salida += b"0000000000 65535 f \n"
    for off in offsets:
        salida += f"{off:010d} 00000 n \n".encode()
    salida += (b"trailer\n<< /Size " + str(len(objetos) + 1).encode() +
               b" /Root 1 0 R /Info 6 0 R /Encrypt 7 0 R /ID [" + hexs(ID0) +
               b" " + hexs(ID0) + b"] >>\nstartxref\n" + str(xref).encode() +
               b"\n%%EOF\n")
    ruta.write_bytes(bytes(salida))
    print(ruta, len(salida), "bytes")


if __name__ == "__main__":
    aqui = Path(__file__).parent
    generar(aqui / "rc4-test.pdf", b"test", b"propietario89",
            "Clave test no debe adivinarse")
