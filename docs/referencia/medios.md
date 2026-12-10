# Medios, adjuntos y pegado

Fuente: FEATURES.md §17 (l. 542-572), §18 (573-584), §19 (585-604). Código: `vault_session.dart` (adjuntos), `file_video_previews.dart`, `paste_url_sheet.dart`, `link_title_fetch.dart`.

## M1. Inserción de imágenes, vídeo, audio y archivos

- **Qué hace**: bloques `image`, `video`, `audio`, `file` desde el selector local o por URL; `file` muestra nombre, tamaño y botón para abrir fuera.
- **Opciones y valores por defecto**: imagen: selector de ficheros (FileType.image) o URL remota (extensiones .png .jpg .gif .webp .bmp .svg); si el texto de un párrafo es una URL de imagen http(s) se convierte en bloque `image`. Vídeo: selector local o URL. Audio: solo selector local según FEATURES.md. Archivo: cualquier tipo.
- **Dónde aparece**: selector de bloques, menú `/`.
- **Reglas y casos límite** (código)
  - Los adjuntos se copian a `<libreta>\attachments\<nombre>`, ruta relativa. Imagen: ruta en `block.text`; file/video/audio/meeting_note: ruta en `block.url`. (`BLOCK_TYPES_AUDIT.md` dice que imagen usa `url`; el código usa `text`.)
  - Nombres: imágenes `<uuid>` + extensión (jpg, jpeg, png, gif, webp, bmp; otras `.bin`); file/video/audio conservan el nombre saneado (`\/:*?"<>|` a `_`, máx. 64 caracteres, defecto «archivo»); colisión añade `_<8 hex>`. Sin hash de contenido (pueden duplicarse). Sin límite de tamaño.
  - Limpieza: al borrar el bloque o cambiar la URL se elimina el adjunto si ya no lo referencia ninguna página ni revisión; solo image, file y video se rastrean (audio no). Borrado sin esperar.
  - Resolución de ruta: `collab-media://`, `file://`, absoluta, relativa a la libreta, o búsqueda por nombre en `attachments`.
  - Importaciones de Notion/Markdown copian a `attachments` los ficheros locales referenciados.
- **Dependencias**: selector de ficheros del SO; vídeo/PDF con visor (Syncfusion en la app antigua).
- **Fuente**: §17 l. 542-563.
- **En la reescritura**: Imagen, Vídeo y audio, Archivo adjunto en F4 tanda 2; «Adjuntos direccionados por contenido» en F1 (el plan cambia el modelo: la app antigua no era direccionada por contenido en el almacén de la libreta; sí en packs de sync/copias).

## M2. Medios de salas de colaboración

- **Qué hace**: imágenes, archivos, vídeo y audio añadidos dentro de una sala se cifran con AES-256-GCM antes de subir y se descifran y cachean al bajar. URI interna `collab-media://<roomId>/<mediaId>`.
- **Opciones y valores por defecto**: no configurable.
- **Dónde aparece**: dentro del bloque en páginas con sala.
- **Reglas y casos límite**: barra de progreso con ETA solo en Android/iOS/macOS; Windows/Linux usan modo simplificado y API REST.
- **Dependencias**: Folio Cloud, plan con colaboración.
- **Fuente**: §17 l. 564-572, §21.
- **En la reescritura**: «Medios cifrados de sala» F7.

## M3. Redimensionado de imágenes

- **Qué hace**: cambia el ancho relativo del medio (`imageWidth`).
- **Opciones y valores por defecto**: 0,2-1,0 (defecto 1,0). Arrastrar el asa; menú contextual: «Más pequeño»/«Más grande» (±10 %), «50 %», «75 %», «100 %». También aplica a video, embed, file, spotify.
- **Dónde aparece**: asa en la esquina inferior derecha y menú contextual.
- **Reglas y casos límite**: bookmark no se redimensiona. Embed: altura 200-560.
- **Dependencias**: ninguna.
- **Fuente**: §18.
- **En la reescritura**: «Imagen (local, URL, redimensionar)» F4 tanda 2.

## M4. Pegado inteligente

- **Qué hace**: al pegar una URL en un bloque de texto, en un bloque de medios vacío o en un marcador, se abre una hoja inferior con modos.
- **Opciones y valores por defecto** (`FolioPasteUrlMode`)

| Modo | Resultado |
|---|---|
| markdownUrl | inserta `[hostname](url)` |
| embed | convierte el bloque a `embed` |
| bookmark | convierte a `bookmark` y busca el título |
| vaultMention | inserta `[título](url)` (en YouTrack/YouTube añade marca) |
| (código) spotify | solo con URL de Spotify |

- **Dónde aparece**: hoja inferior tras `Ctrl+V`.
- **Reglas y casos límite**: URLs de GitHub y PDF solo insertan marcador. Un texto multilínea con sintaxis Markdown se convierte en bloques (`_pasteMarkdownAsBlocks`). **Solo se lee texto plano del portapapeles**: no se pegan imágenes, ficheros ni HTML (código). Tampoco hay zona de soltar ficheros en el editor, solo en la página Drive (el plan asume pegado y arrastre de ficheros: ver diferencias).
- **Dependencias**: red para el título (timeout 6 s, UA «Folio/1.0 (link preview)»).
- **Fuente**: §19; `paste_url_sheet.dart`.
- **En la reescritura**: «Pegado inteligente de URL y Markdown» F4 tanda 1; «Pegado de imágenes y ficheros» F4 tanda 2 (**no existía en la app antigua**).
