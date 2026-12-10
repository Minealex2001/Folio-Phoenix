# Importar y exportar

Fuente: FEATURES.md §27 (l. 1508-1522), §28 (1523-1536), §40 (1837-1858), §41 (1859-1867). Código: `lib\services\notion_import\`, `lib\services\page_export\`, `lib\services\page_import\`, `lib\features\drive\`, `lib\features\workspace\`.

## X1. Exportar e importar página

- **Qué hace**: exporta la página abierta y la importa desde fichero.
- **Opciones y valores por defecto**: exportar: Markdown, HTML, Texto, JSON (`folio.page.v1`), PDF (botón «Exportar» de la barra; el nombre del botón es «Exportar Markdown»). Importar: `.md`, `.markdown`, `.txt`, `.json`, `.html`, `.htm`, `.pdf`. Para no-PDF se pregunta «Folio nueva» / «Anexar a la actual» / «Reemplazar actual» (las dos últimas solo con página abierta). PDF: «Texto completo + anotaciones» o «Solo anotaciones» (resaltados y notas), siempre a página nueva; el texto va con encabezado por página.
- **Dónde aparece**: botones «Importar Markdown»/«Exportar» de la barra, acciones rápidas de Inicio, import desde Ajustes.
- **Reglas y casos límite**: el import Markdown reconoce encabezados, listas, tareas, citas, código, tablas, imágenes y bloques de bloque/enlace; los ficheros locales referenciados se copian a `attachments`. El `.ics` de tareas: ver `inicio-y-tareas.md`.
- **Dependencias**: visor PDF (la app antigua usa Syncfusion).
- **Fuente**: §27-§28, §40; código.
- **En la reescritura**: «Importar/exportar Markdown, HTML, JSON y PDF» F6; la exportación JSON y la elección de modo no figuran.

## X2. Drive (archivos de la libreta)

- **Qué hace**: página especial «Drive» para gestionar ficheros subidos; única zona donde se aceptan ficheros arrastrados.
- **Opciones y valores por defecto**: subir (selector o arrastrar), carpetas; interruptor «Eliminar originales al importar» (`driveDeleteOriginalsOnUpload`, false; en Ajustes > Libreta).
- **Dónde aparece**: tipo de página `drive`.
- **Reglas y casos límite**: detalles de límites y vistas: no documentado.
- **Dependencias**: ninguna.
- **Fuente**: §41; código `lib\features\drive\`.
- **En la reescritura**: «Drive» F6.

## X3. Importar desde Notion

- **Qué hace**: dos vías: ZIP exportado de Notion y API de Notion con OAuth.
- **Opciones y valores por defecto**: ZIP: «Importar zip de Notion» (Ajustes > Libreta y onboarding) a libreta nueva; API: «Conectar con la API de Notion» (OAuth con retorno `folio://oauth/notion/callback`; en web, ventana emergente). Las importaciones de Notion **fuerzan libreta cifrada** (contraseña ≥10 y «Buena»). Convierte bloques, propiedades y adjuntos; `lastImportInfo` registra el origen.
- **Dónde aparece**: onboarding («Tengo datos para importar» > Notion), Ajustes > Libreta > «Copia / importar».
- **Reglas y casos límite**: soporta jerarquía de páginas y subpáginas; límites de la API de Notion: no documentado. Existe una «promoción» de mes de bonificación Notion en FEATURES.md (no verificada).
- **Dependencias**: cuenta/token de Notion; backend para el intercambio OAuth.
- **Fuente**: §27; código.
- **En la reescritura**: «Importar Notion (ZIP y API)» F6.

## X4. Importar y exportar la libreta, copias

Véase `sync-y-copias.md` (Y3, Y4) para copias ZIP y programadas.
