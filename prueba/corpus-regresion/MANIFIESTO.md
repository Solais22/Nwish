# Corpus de regresión — auditoría v0.86 (v0.96, punto 10)

Primera mitad del punto 10 del orden de auditoría: reunir los
sintéticos de v0.87–v0.95 en un corpus ejecutable en la suite
(`tests/corpus_regresion.rs`) ANTES de partir las funciones
gigantes. El refactor va después y solo con este corpus verde.

Cada fixture es el PDF sintético original de la versión que
corrigió el defecto (generadores en el historial de cada versión);
la expectativa es la medida entonces y re-sondeada en v0.95.
La prueba convierte por la API pública y afirma sobre el XML del
.docx y el reporte. Revertir una regla debe hacer fallar el corpus
aunque se borre la prueba unitaria de esa regla.

| Fixture | Regla | Defecto que fija | Expectativa |
|---|---|---|---|
| v087-artefactos.pdf | R135 | /Artifact Header/Footer borrado en silencio, fuga EMC, verificador 100% | header/footer reales, descarte contado por clase, nota ≤99,9 |
| v088-contraste.pdf | R136 | blanco invisible en limpio al quitar fondos | limpio sin FFFFFF/D9D9D9 huérfanos, ≥5 oscurecidos; fiel conserva |
| v089-rc4-clave.pdf + fixtures-aes256/ | R137 | cifrado sin clave: Word vacío, claves adivinadas | E006 sin clave/incorrecta, abre con usuario y propietario, destino intacto |
| v090-saltillo.pdf | R138 | glifo de respaldo al final de la línea | saltillo entrelazado dentro de la palabra |
| v090-arabe.pdf | R139 | árabe visual al revés, sin w:rtl | orden lógico, w:rtl/w:bidi, latino intacto |
| v091-completo/truncado/blanco/sin-eof/flujo-roto.pdf | R140 | verificador 100% sobre truncado | 100 / 33,3 con perdidas [2,3] / 100 / ≤99,9 / 66,7 con perdida [2] |
| v092-bordes(-relleno).pdf | R141 | bordes BFBFBF sz=4 fijos | color medido 0000FF/FF0000, 0 BFBFBF |
| v092-vmerge(-cerrada).pdf | R142 | vMerge de una línea perdido | vMerge×2; control cerrada 0 |
| v092-gridspan-*.pdf | R143 | gridSpan perdido con encabezado centrado, columnas fantasma | gridSpan 2/2/3 en tabla; control sin span |
| v093-justificado-*.pdf, centrado-real, verso-centrado, izquierda | R144 | justificado sin última corta → centrado | jc=both (ambos modos); controles center/sin jc |
| v094-redondeado, panel-solo, panel-vacio | R145 | radio redondeado tirado (rect) | roundRect adj 15000/16667/50000 |
| v094-girado-cuerpo.pdf | R146 | girado en cuerpo a horizontal | 2× rot=16200000 en fiel |
| v094-hueco-*.pdf | R147 | hueco antes de forma en línea no pagado | hueco 40 pt pagado (before ≥600 twips); resto convierte |
| v094-linea-titulo.pdf | R148 | línea de título duplicada en limpio | solo pBdr, 0 formas, ambos modos |
| v094-marcadores.pdf | R149 | marcador no conservado (•/o) | lvlText medido -, ▪, • |
| v095-bomba-trazado.pdf | R150 | bomba de trazado sin aviso | título presente + aviso de cota (E009) |
| v095-legitimo-denso.pdf | R150 | control: denso legítimo | 4.001 fragmentos sin degradación |
| v095-bomba-operadores.pdf | R150 | 3.000.000 de (a) Tj: 5,9 GB | fixture fijado, prueba `#[ignore]` (~18 s): correr a mano con `cargo test -- --ignored` |

## No cabe como fixture (declarado)

- **Bomba de operadores en la suite normal**: ~18 s por corrida;
  va ignorada con motivo, no ausente. La cota también la fijan
  `corpus_r150_cota_memoria` (trazado) y las unitarias R150.
- **Seis documentos de medición** (árbol, pesado, demo, informe,
  catálogo, artículo): dos son documentos personales/de terceros
  y no entran al repo; su medición sigue en el ciclo de versión
  (convertir + medir), no en la suite.
- **Word real del teléfono y render WordCraft**: la suite afirma
  sobre XML/reporte (plano declarado); la confirmación visual
  sigue siendo externa, como hasta ahora.
- **Higiene v0.95** (README/LICENSE/rust-version): la verifica el
  empaquetador en cada ZIP, no un fixture PDF.
