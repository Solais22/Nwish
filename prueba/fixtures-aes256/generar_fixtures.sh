#!/bin/bash
# Genera los fixtures cifrados de v0.44 a partir de base.pdf con qpdf 11.9.0.
# Contraseñas de prueba (solo para estos fixtures, sin datos reales):
#   usuario:     "usuario44"
#   propietario: "propietario44"
# Uso: bash generar_fixtures.sh   (se ejecuta dentro de este directorio)
set -e
cd "$(dirname "$0")"
python3 generar_base.py base.pdf

# AES-256 V=5 R=6 (por defecto en qpdf para 256 bits), usuario + propietario.
qpdf --encrypt --user-password=usuario44 --owner-password=propietario44 --bits=256 -- base.pdf aes256-usuario-propietario.pdf
# AES-256 V=5 R=5 (obsoleto, --force-R5).
qpdf --encrypt --user-password=usuario44 --owner-password=propietario44 --bits=256 --force-R5 -- base.pdf aes256-r5.pdf
# AES-256 solo propietario (usuario vacío: se abre sin contraseña).
qpdf --encrypt --user-password= --owner-password=propietario44 --bits=256 -- base.pdf aes256-solo-propietario.pdf
# AES-256 solo usuario (propietario vacío; qpdf exige --allow-insecure).
qpdf --encrypt --user-password=usuario44 --owner-password= --bits=256 --allow-insecure -- base.pdf aes256-solo-usuario.pdf
# AES-256 con metadatos en claro (EncryptMetadata=false): el stream
# /Metadata queda sin cifrar aunque el resto sí lo esté.
qpdf --encrypt --user-password=usuario44 --owner-password=propietario44 --bits=256 --cleartext-metadata -- base.pdf aes256-cleartext-metadata.pdf
# RC4-128 V=2 R=3 (regresión: lo abre lopdf, no el código AES nuevo).
qpdf --allow-weak-crypto --encrypt --user-password=usuario44 --owner-password=propietario44 --bits=128 --use-aes=n -- base.pdf rc4-128.pdf
# RC4-40 V=1 R=2 (regresión).
qpdf --allow-weak-crypto --encrypt --user-password=usuario44 --owner-password=propietario44 --bits=40 -- base.pdf rc4-40.pdf

ls -l *.pdf
