# Plan: importar de otras aplicaciones

Pedido por el dueño el 2026-12-28: mejorar Notion, «el más usado», y poder importar de otras aplicaciones. Aprobado ese día, en este orden.

| Paso | Qué | Estado |
|---|---|---|
| 1 | ZIP «Markdown y CSV» de Notion, sin las pérdidas que tenía | Hecho (2026-12-28) |
| 2 | ZIP en HTML de Notion | Hecho (2026-12-28), comprobado con la exportación real del dueño; es el que recomienda Folio |
| 3 | Evernote (`.enex`) | Hecho (2026-12-28); sin probar con una exportación real |
| 4 | Conectar con Notion por su API, sin ZIP | Hecho (2026-12-28); probado con el Notion del dueño (2026-12-29) |
| 5 | Word (`.docx`, también Google Docs), Google Keep (Takeout), Trello (JSON) | Hecho (2026-12-29); Word, con documentos reales de otros; Keep, Trello y Google Docs, sin una exportación real |
| 6 | Logseq y Roam | Sin hacer |
| — | «¿De dónde vienes?»: pantalla con cada aplicación y cómo exportar de ella; Notas de Apple, Bear y Craft salen en Markdown y necesitan solo la guía | Hecha (2026-12-28) para Notion, OneNote, Evernote y Obsidian; Word, Keep y Trello (2026-12-29); las guías de Notas de Apple, Bear y Craft, sin hacer |

## 1. El ZIP de Markdown (hecho)

`crates/interop/src/notion_rows.rs` (columnas, filas y celdas), `import.rs` y `mdin.rs`:

- **Título entero** de cada página, de su primer encabezado: el nombre del fichero lo trae cortado y sin `/ : ?`.
- **Filas con el mismo título**: cada una abre su página; se distinguen por sus propiedades.
- **Orden de Notion**: las subpáginas, por el sitio de su enlace en la página; las filas, por el CSV. En la raíz no viene, y van por título.
- **Archivos de una propiedad**: se importan y van en la columna, de tipo «Archivos». Una página suelta, sin su base de datos, los lleva al final.
- **Relaciones**: de verdad, entre las tablas del ZIP (2026-12-29). Si la otra tabla no viene, enlaces a sus páginas.
- **Fechas con hora y con fin**: en la misma propiedad (2026-12-29). Solo en una página suelta, cuya tabla no viene, el fin va en otra.
- **Precios y porcentajes**: número, con su unidad. Con dos monedas en la misma columna, texto como antes.
- **`<details>`**: desplegable, también dentro de una lista. Vale para cualquier Markdown.
- **Enlaces a `notion.so`** de una página que venía en el ZIP: a esa página. YouTube, Vimeo y Spotify solos en una línea: incrustados.

Comprobado con la exportación real del dueño, contando solo cantidades (`FOLIO_NOTION_REAL`, prueba `real_notion_export_counts`). Esa copia no trae desplegables ni relaciones: eso solo está probado con muestras hechas a mano.

Lo que ese ZIP no trae: vistas y filtros, tipos de propiedad (se deducen), colores, columnas, portadas, iconos y fechas de creación.

## 2. El ZIP de HTML (hecho)

`crates/interop/src/notion_html.rs` lee cada página (`Título <id>.html`); los CSV, las carpetas y los espacios de equipo son los mismos que en el de
Markdown y siguen el mismo camino. Trae de más: desplegables (también los títulos que pliegan, como desplegable grande), columnas, índice, colores de
fondo, portadas, iconos (los de Notion, como el emoji más parecido), descripción, comentarios (al final de la página, en un desplegable) y el **tipo de
cada propiedad**, que ya no se deduce.

- Una columna de Folio lleva cualquier bloque (2026-12-29).
- Los colores de letra y de fondo se conservan, también los de un bloque entero. Las bases de datos siguen sin sus vistas ni sus filtros: no vienen en ningún ZIP.
- Con las dos exportaciones reales del dueño, las mismas 225 páginas, 22 bases de datos y 160 filas. Sin ver en una exportación real: ecuaciones, marcadores
  web, relaciones y los comentarios dentro del texto.
- De paso, en los dos ZIP: la carpeta de subpáginas de dos páginas con el mismo título (`Título 1ab8-8110`) va con la suya.

## 3. Evernote (hecho)

`crates/interop/src/evernote.rs`. El formato es el que publica Evernote (<http://xml.evernote.com/pub/evernote-export4.dtd>,
<http://xml.evernote.com/pub/enml2.dtd>); lo que su aplicación actual añade en `style` (`--en-todo`, `--en-codeblock`, `--en-task-group`,
`--en-highlight`) no está documentado y falta verlo en un `.enex` real.

- Texto, listas, casillas, código, tablas, resaltados, imágenes, archivos, etiquetas, fechas y la dirección de origen (propiedad «Origen»).
- Tareas: tareas de Folio, con fecha, hora, repetición y aviso. El recordatorio de una nota pasa a ser una tarea al principio de ella.
- Enlaces entre notas: el fichero no trae identificadores, así que van a la única nota con ese título; si no está o se repite, siguen abriendo Evernote.
- Varios `.enex`, o una carpeta con ellos: cada libreta, una carpeta. Un fichero cortado da lo que tiene.
- Los colores del texto pasan al más parecido de los nueve de Folio. Lo cifrado no se puede abrir: queda un aviso con su pista.

## 4. La API de Notion

- Maqueta (con «¿De dónde vienes?»): `crates/ui/mockup/importar/`, aprobada por el dueño (2026-12-28).
- Una opción aparte; el ZIP se queda. El dueño aceptó que esta parte use internet (2026-12-28): «Nada se descarga de internet» solo valdrá para los ficheros.
- El usuario pega un token personal, que va al llavero. En los planes gratis y Business, por defecto solo los crean los propietarios del espacio
  (<https://developers.notion.com/guides/connections-and-tokens/personal-access-tokens>).
- Páginas en «Notion-flavored Markdown» (`GET /v1/pages/{id}/markdown`, versión `2026-12-01`), propiedades con su tipo y vistas con filtros.
- Límite: 180 peticiones por minuto, 600 en Business y Enterprise (<https://developers.notion.com/reference/request-limits>): tiene que seguir en segundo
  plano y poder reanudarse.

### Con una cuenta de verdad (2026-12-29)

Lo que se perdía en la prueba del dueño, y qué se hizo:

- **Bases de datos vinculadas** (27 de 49 en su espacio). La API las da sin origen propio (`data_sources: []`), solo con vistas; se tomaban por cerradas y
  la página se quedaba vacía o con un enlace que no llevaba a ningún sitio. Ahora se leen sus vistas (`/v1/views`), se busca la base de datos de su
  `data_source_id` y en la página va **la misma tabla**: un bloque `database` con el `syncGroupId` del original y su propio `dbPlace`. El JSON, igual en
  todas, lleva las vistas de todos los sitios, cada una con su `place`; cada bloque enseña solo las suyas (`folio_core::database::place`).
- **Los valores de las filas**: desde la versión `2026-12-01`, la consulta de filas solo da el título si no se piden las demás propiedades
  (`filter_properties`, <https://developers.notion.com/guides/get-started/upgrade-guide-2026-12-01>). No se pedían, y todas las columnas llegaban vacías.
- **Filtros**: también los rápidos (`quick_filters`) y los de un grupo de estados. En la página de una fila (un proyecto) Notion no da el filtro «las de este
  proyecto»: si hay una sola relación con esa tabla y alguna fila la usa, se pone. Una fila nueva
  hecha ahí nace con ese enlace (`View::defaults`).
- **Imágenes en columnas**: se quedan en su columna. **De otras webs** (y portadas): se traen al copiar; de las que ya no están, se dice.
- Lo que Notion no da y sigue sin venir: Gist, Loom y objetos de otras aplicaciones, y los filtros que su API no cuenta.

## 5. Word, Google Keep y Trello (hecho, 2026-12-29)

`crates/interop/src/others.rs` reconoce cada cosa por lo que lleva dentro, nunca por el nombre. Probado con muestras hechas a mano
(`others_tests.rs`). Sin una exportación real de Keep ni de Trello, ni un `.docx` descargado de Google Docs.

**Word** (`word.rs`, ecuaciones en `omml.rs`; formato ECMA-376). `.docx`, `.docm` y `.dotx`; el `.doc` antiguo no se lee y se dice. Comprobado además con
unos 50 documentos de las pruebas de bibliotecas públicas, y con lo que escriben Pandoc y LibreOffice.

- Un documento, una página. El título es el del estilo «Título»; si no, el nombre del fichero.
- Títulos, listas, casillas, código, citas, tablas, imágenes, resaltados, enlaces, notas al pie, comentarios, índice y ecuaciones. Las fechas, del documento.
- Los cambios sin aceptar entran como aceptados. Los colores del texto pasan al más parecido. No se conservan encabezados, pies ni gráficos; los dibujos EMF, WMF y TIFF quedan como archivo.
- Junto a notas en Markdown (Obsidian, Notion), un `.docx` sigue siendo un archivo adjunto de ellas, no una página.
- Google Docs: Archivo › Descargar › Word (<https://support.google.com/docs/answer/49114>).

**Google Keep** (`keep.rs`). El ZIP de Takeout (<https://support.google.com/keep/answer/10017039>), una carpeta o los `.json` sueltos. Google no publica el formato:
los campos son los que lee el importador de Obsidian.

- Una nota, una página: primero las fijadas y después las últimas editadas. Las archivadas, en la carpeta «Archivadas». La papelera no se importa.
- Listas como casillas, etiquetas, imágenes, audio, enlaces y fechas. Sin título, la primera línea. Los colores se pierden.
- Si en el Takeout también hay documentos de Word, vienen; el resto del ZIP no se toca.

**Trello** (`trello.rs`). El JSON del tablero (<https://support.atlassian.com/trello/docs/exporting-data-from-trello/>), o el ZIP del espacio de trabajo (Premium).

- Un tablero, una página con su tablero de Folio; cada lista, una columna; cada tarjeta, una tarea con su fecha, etiquetas, subtareas, descripción, campos y comentarios.
- Lo archivado va a una columna oculta, «Archivadas». Una lista que se llama «Hecho», «En proceso»… en cualquiera de los seis idiomas usa la columna de Folio con ese sentido.
- Una tarea de Folio tiene un solo responsable: los demás, en la descripción. Los archivos subidos a Trello quedan como enlaces: el JSON no los trae.
- Trello solo exporta las últimas 1.000 acciones: en un tablero grande faltarán comentarios antiguos.

## El diseño de Notion en Folio (2026-12-29)

Pedido por el dueño: «traer ese diseño, estas vistas nuevas, a Folio». Maqueta aprobada: `crates/ui/mockup/diseno/`. No son cosas de la importación: se
crean y se cambian en Folio igual, en el ordenador, en la web y en Android, y salen al exportar y al publicar. Lo que decide vive en
`crates/core/src/database/`; cada sitio solo lo pinta.

1. **Gráficos** (`chart.rs`): vista nueva de una base de datos, con columnas, barras, líneas, anillo y número. Sus opciones van en la columna derecha.
2. **Columnas con cualquier bloque**: una base de datos, un tablero o un vídeo dentro de una columna son los mismos de la página.
3. **Bases de datos más limpias** (`layout.rs`): sin marco, con su nombre (`TITLE` en `extra`), tan altas como lo que enseñan, y las herramientas al
   acercarse. Tablas, listas y galerías agrupadas, con sumas por grupo; tarjetas en tres tamaños, con portada.
4. **Avisos con bloques dentro**: lo que va debajo de un aviso con más sangría es suyo. Intro dentro de un aviso sigue dentro; en una línea vacía, sale.
5. **Panel** (`panel.rs`, `"dashboard"`): varias vistas de la misma base de datos en una cuadrícula de doce columnas. Las de dentro son vistas normales sin
   pestaña. Se llevan de sitio por su nombre y se ensanchan por el borde. En el teléfono, una debajo de otra; al tocarla se abre entera.

De Notion se traen por la API (`GET /v1/views/{id}`, <https://developers.notion.com/reference/retrieve-a-view>) la configuración de cada vista y las filas de
sus «dashboards». No vienen: los paneles que mezclan tablas distintas (cada vista queda en su tabla). El alto fijo de una fila de
Notion no se usa: cada vista mide lo que enseña.

## Lo que Notion tenía y Folio no (2026-12-29)

El dueño: «si se importa bien y añadiendo todas esas funciones que tiene Notion que nosotros no tenemos». Todo es de Folio, no de la importación: se crea y
se cambia aquí igual, en el ordenador, en la web y en Android, y sale al exportar y al publicar.

1. **Relaciones entre tablas** (`around.rs`, `folio_store::related`): una propiedad apunta a otra base de datos de la libreta y, si se quiere, se ve en las
   dos. Lo escrito en un lado llega solo al otro, también con la otra página cerrada. Una base de datos a la que se apunta tiene su `syncGroupId`.
2. **Resúmenes** (`rollup.rs`) de la tabla relacionada, con todos los cálculos de Notion, y **fórmulas** (`formula/`) con el idioma de Notion
   (<https://www.notion.com/help/formula-syntax>): listas, `let`, `map`, `filter`, fechas y texto con formato; saltan por las relaciones.
3. **La página de una fila** (`rowOf` en la página) enseña su fila de verdad bajo el título: lo que se cambia ahí cambia en la tabla. Cualquier fila se abre como página (`Store::open_row`) y
   las dos se llaman siempre igual: cambiar el nombre en un sitio lo cambia en el otro.
4. **Fechas** con hora y con fin en una sola propiedad (`value::When`); el calendario las ocupa enteras.
5. **Personas** («Yo» en un filtro), **lugares** (`geo.rs`), **creada, cambiada, por quién** e **identificador** (`stamp.rs`).
6. **Filtros** (`filter.rs`): los de Notion, con momentos («hace una semana», «esta semana»), personas, filas relacionadas y «alguno, todos, ninguno».
7. **Formulario** (`form.rs`) y **mapa** (`map.rs`, con las costas de Natural Earth, dominio público, dentro de Folio: sin internet), vistas nuevas.
8. **Colores de letra** y de fondo, en el texto y en el bloque.

Sin venir de Notion, porque su API no lo da: lo que hace un botón, los bloques a medida de otras aplicaciones y los archivos que dice no tener. Se dice, con
un enlace a Notion. En los ZIP, además, Notion deja fuera las vistas y los filtros.
