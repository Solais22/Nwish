# Fixtures de cifrado (v0.44; rc4-test.pdf en v0.89)

PDF pequeños para probar la apertura de PDFs cifrados. Ninguno
contiene datos reales de ningún usuario: el documento base se genera
a mano (`generar_base.py`: 1 página, título + párrafo + tabla 2x2 +
imagen RGB 8x8 + /Info con /Title y /Author) y se cifra con qpdf.

## Procedencia

- `base.pdf`: generado por `generar_base.py` (sin dependencias).
- Todos los demás salvo `rc4-test.pdf`: generados por
  `generar_fixtures.sh` con **qpdf 11.9.0** (`/usr/bin/qpdf`),
  productor de referencia.
- `rc4-test.pdf`: generado por `generar_rc4_test.py` (manejador
  estándar RC4 propio, sin qpdf), clave de usuario `test` y de
  propietario `propietario89`. Es el caso R137: hasta v0.88 el
  motor adivinaba "test" y lo abría sin pedir la clave.
- Verificados con dos lectores independientes: `pdftotext`
  (poppler 24.02.0) y `pypdf` 7.2.0: ambos abren cada fixture con su
  contraseña y extraen el texto del documento base.

## Contraseñas (solo para estos fixtures)

- Usuario: `usuario44`
- Propietario: `propietario44`

## Archivos

| Archivo | Cifrado | Contraseña que abre |
|---|---|---|
| `base.pdf` | ninguno | — |
| `aes256-usuario-propietario.pdf` | AES-256, V=5, R=6 | usuario `usuario44` o propietario `propietario44` |
| `aes256-r5.pdf` | AES-256, V=5, R=5 | usuario `usuario44` o propietario `propietario44` |
| `aes256-solo-propietario.pdf` | AES-256, V=5, R=6 | usuario vacío (se abre sin contraseña); propietario `propietario44` |
| `aes256-solo-usuario.pdf` | AES-256, V=5, R=6 | usuario `usuario44` (propietario vacío) |
| `aes256-cleartext-metadata.pdf` | AES-256, V=5, R=6, EncryptMetadata=false | usuario `usuario44` o propietario `propietario44` (el stream /Metadata va en claro) |
| `rc4-128.pdf` | RC4-128, V=2, R=3 | usuario `usuario44` o propietario `propietario44` |
| `rc4-40.pdf` | RC4-40, V=1, R=2 | usuario `usuario44` o propietario `propietario44` |
| `rc4-test.pdf` | RC4-128, V=2, R=3 | usuario `test` o propietario `propietario89`; sin clave debe dar E006 (no adivinar) |

Los casos «sin contraseña» y «contraseña incorrecta» de los tests
usan estos mismos archivos sin pasar contraseña (o con una
incorrecta): desde v0.89 (R137) deben dar error E006 sin crear ni
sobrescribir el .docx destino, no un Word vacío.

## Regeneración

```sh
bash generar_fixtures.sh
```

Regenera `base.pdf` y todos los cifrados. Las sales y los IV son
aleatorios en cada ejecución, así que los bytes cambian pero el
contenido y las contraseñas son los mismos.
